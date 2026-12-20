//! Desktop Album workspace. All editors and controls operate on the shared Project/Shared engine.
use super::*;
mod home;
mod listening;
mod history;
mod drum_view;
pub(in crate::ui) use drum_view::{drum_has_keys, pad_key, PAD_KEYS, PAD_QUEUE};
mod drum_roll;
pub(super) mod lanes;
mod mixer_dock;
mod mixer_nodes;
pub(super) mod playlist_fx;
mod patterns;
mod piano_widgets;
mod recording;
mod plugin_picker;
mod theme_gallery;
pub(in crate::ui) mod save_sheet;
pub(in crate::ui) mod notes;

pub(super) const DRUM_OPEN: &str = "album_drum_open";
const MIX_CHANNEL: &str = "album_mixer_selected_bus";
const ALBUM_SESSION: &str = "album_view_session";

/// What the message line shows, and the last values of the two message sources it watches.
#[derive(Clone,Default)]
struct Notice { seen_status:String, seen_msg:String, text:String, at:f64, error:bool }

impl Notice {
    fn show(&mut self,text:&str,now:f64) {
        let low=text.to_lowercase();
        self.error=["fail","error","could not","cannot","not enough","no room","not loaded","not available","no available",
            "nothing to","no free","required","locked","invalid","слишком","сначала","не получилось","выдели аудио"].iter().any(|word|low.contains(word));
        self.text=text.to_owned();
        self.at=now;
    }
}

const ESC_PRESSED:&str="album_esc_pressed";
const ESC_LAYERS:&str="album_esc_layers";
const ESC_TEXT:&str="album_esc_text_focus";

/// Escape of this frame for the album workspace. A popup or a text field open at that moment takes it for itself.
fn esc_begin(ctx:&egui::Context) {
    let typing=ctx.data(|d|d.get_temp::<bool>(egui::Id::new(ESC_TEXT))).unwrap_or(false);
    let popup=ctx.memory(|m|m.any_popup_open());
    let pressed=ctx.input(|i|i.key_pressed(egui::Key::Escape)) && !typing && !popup;
    let pass=ctx.cumulative_pass_nr();
    ctx.data_mut(|d|d.insert_temp(egui::Id::new(ESC_PRESSED),(pass,pressed)));
}

fn esc_end(ctx:&egui::Context) {
    // egui drops the focus before the frame that sees Escape, so the focus of the previous frame is what counts
    let typing=ctx.wants_keyboard_input();
    ctx.data_mut(|d|d.insert_temp(egui::Id::new(ESC_TEXT),typing));
}

/// None outside the album workspace.
fn esc_now(ctx:&egui::Context)->Option<bool> {
    let pass=ctx.cumulative_pass_nr();
    ctx.data(|d|d.get_temp::<(u64,bool)>(egui::Id::new(ESC_PRESSED))).filter(|state|state.0==pass).map(|state|state.1)
}

/// Every closable panel calls this while it is open. In the album workspace only the most recently opened one
/// gets Escape; the other workspaces keep reacting to the key directly.
/// The count-in that is running: (tick where the recording starts, metronome before it).
pub(super) const COUNT_IN:&str="album_count_in";
const COUNT_IN_OFF:&str="count_in_off.txt";
static COUNT_IN_FLAG:std::sync::atomic::AtomicU8=std::sync::atomic::AtomicU8::new(0); // 0 not read, 1 on, 2 off
pub(super) fn count_in_on()->bool {
    use std::sync::atomic::Ordering::Relaxed;
    if COUNT_IN_FLAG.load(Relaxed)==0 {COUNT_IN_FLAG.store(if std::path::Path::new(COUNT_IN_OFF).exists() {2} else {1},Relaxed);}
    COUNT_IN_FLAG.load(Relaxed)==1
}
fn set_count_in(on:bool) {
    COUNT_IN_FLAG.store(if on {1} else {2},std::sync::atomic::Ordering::Relaxed);
    if on {let _=std::fs::remove_file(COUNT_IN_OFF);} else {let _=std::fs::write(COUNT_IN_OFF,"");}
}

pub(super) fn esc_layer(ctx:&egui::Context,id:egui::Id)->bool {
    let Some(pressed)=esc_now(ctx) else {return ctx.input(|i|i.key_pressed(egui::Key::Escape));};
    let pass=ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let layers=d.get_temp_mut_or_default::<Vec<(egui::Id,u64)>>(egui::Id::new(ESC_LAYERS));
        layers.retain(|layer|layer.1+1>=pass);
        match layers.iter_mut().find(|layer|layer.0==id) {Some(layer)=>layer.1=pass,None=>layers.push((id,pass))}
        pressed && layers.last().is_some_and(|layer|layer.0==id)
    })
}

/// The clip whose tools an editor is showing: (frame, clip).
const CLIP_BLOCKS:&str="album_clip_blocks";
/// The MIDI clip whose settings are open in the right sidebar.
const MIDI_CLIP_SIDEBAR:&str="album_midi_clip_sidebar";

/// One block of an editor: a small title and its buttons.
fn block(ui:&mut Ui,title:&str,wide:bool,add:impl FnOnce(&mut Ui)) {
    Frame::none().stroke(Stroke::new(1.0,surface_edge())).rounding(rr(8.0)).inner_margin(Margin::symmetric(8.0,4.0)).show(ui,|ui| {
        ui.horizontal(|ui| {
            if wide {
                ui.set_min_width(ui.available_width());
                ui.add_sized([44.0,24.0],egui::Label::new(RichText::new(title).size(fs(11.0)).color(muted())));
            } else {
                ui.label(RichText::new(title).size(fs(11.0)).color(muted()));
            }
            add(ui);
        });
    });
}

/// A tick box with a visible frame (the plain one melts into a dark panel).
fn check(ui:&mut Ui,on:&mut bool,label:&str)->egui::Response {
    ui.scope(|ui| {
        let widgets=&mut ui.visuals_mut().widgets;
        for state in [&mut widgets.inactive,&mut widgets.hovered,&mut widgets.active] { state.rounding=egui::Rounding::same(3.0); }
        widgets.inactive.bg_stroke=Stroke::new(1.2,muted());
        ui.checkbox(on,label)
    }).inner
}

/// Escape with no panel open: it clears the clip selection.
fn esc_free(ctx:&egui::Context)->bool {
    let pass=ctx.cumulative_pass_nr();
    esc_now(ctx)==Some(true) && !ctx.data(|d|d.get_temp::<Vec<(egui::Id,u64)>>(egui::Id::new(ESC_LAYERS)))
        .is_some_and(|layers|layers.iter().any(|layer|layer.1+1>=pass))
}

#[derive(Clone,Copy)]
pub(super) struct FxDrag { pub bus:usize, pub index:usize }

/// Every side panel of the PC layout: the full height of the window, flush with its edge, straight corners.
fn side_panel_frame(right:bool)->Frame {
    let corners=if right {egui::Rounding {nw:edge_rr(12.0),sw:edge_rr(12.0),..Default::default()}} else {egui::Rounding {ne:edge_rr(12.0),se:edge_rr(12.0),..Default::default()}};
    Frame::none().fill(surface_fill()).stroke(Stroke::new(1.0,surface_edge())).rounding(corners).inner_margin(12.0)
}

/// Height left for the body of a side panel under its header.
fn side_panel_body(ui:&Ui)->f32 { (ui.ctx().screen_rect().bottom()-12.0-ui.cursor().top()).max(80.0) }

impl WinteriaApp {
    pub(super) fn album_workspace(&mut self, ctx: &egui::Context) {
        esc_begin(ctx);
        // a card of the start screen may still be playing
        self.album_stop_preview();
        if toolbar_requested(ctx,"Metronome"){self.project.metronome=!self.project.metronome;}
        if toolbar_requested(ctx,"Record microphone to audio track"){self.m_voice_record();}
        if toolbar_requested(ctx,"Record notes in Piano Roll"){self.rec_mode=0;self.m_toggle_studio_record(ctx);}
        if toolbar_requested(ctx,"Auto Play · Repeat Playlist"){self.project.loop_on=!self.project.loop_on;}
        if toolbar_requested(ctx,"Toggle browser"){ctx.memory_mut(|m|m.request_focus(egui::Id::new("m_browser_search")));}
        if toolbar_requested(ctx,"Playlist options"){ctx.data_mut(|d|d.insert_temp(egui::Id::new("m_studio_menu_overlay"),true));}
        // Function keys open context editors, leaving the Playlist as the main work surface.
        if self.m_sec == 4 {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(MIXER_SHEET), true));
            self.m_sec = SEC_PLAYLIST;
        } else if self.m_sec == 1 {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new(DRUM_OPEN), true));
            self.m_sec = SEC_PLAYLIST;
        }
        // Ableton's Tab: Playlist <-> Session
        if !ctx.wants_keyboard_input() && !roll_ui::roll_has_focus(ctx) && ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Tab)) {
            let on=ctx.data(|d|d.get_temp::<bool>(egui::Id::new(ALBUM_SESSION))).unwrap_or(false);
            ctx.data_mut(|d|d.insert_temp(egui::Id::new(ALBUM_SESSION),!on));
        }
        mobile_background(ctx);
        self.album_record_end();
        self.album_dock(ctx);
        self.album_voice_window(ctx);
        self.album_message_line(ctx);
        self.m_browser_sidebar(ctx);
        if !self.album_editor_sidebar(ctx) {self.album_patterns_panel(ctx);}
        // the mixer docks on the right, as the Drum Rack does on the left
        self.album_node_sheet(ctx);
        // after the side panels: the bar belongs to the Playlist and ends where its ruler does
        if toolbar_requested(ctx,"Select clips") {
            let id=egui::Id::new("m_playlist_select");
            let on=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false) && !self.arr.auto_edit;
            ctx.data_mut(|d|d.insert_temp(id,!on));
            self.arr.auto_edit=false;self.arr.tool=0;self.arr.sel_clip=None;self.arr.sel.clear();
        }
        self.album_header(ctx);
        egui::CentralPanel::default().frame(Frame::none().fill(p_bg()).inner_margin(2.0)).show(ctx, |ui| {
            mobile_visuals(ui);
            let section = self.m_sec;
            self.m_sec = SEC_PLAYLIST;
            if ctx.data(|d|d.get_temp::<bool>(egui::Id::new(ALBUM_SESSION))).unwrap_or(false) {
                // as in FL: the tracks on the left and the scenes across on top, the mixer of the session along the bottom
                // the node mixer is not needed here: the session takes the whole page
                crate::ui::session_ui::show(ui,&mut self.project,&self.shared,&mut self.lib,&mut self.arr);
            } else {
                self.album_playlist_alive(ui);
            }
            self.m_sec = section;
        });
        self.album_one_left_panel(ctx);
        if self.m_sec == SEC_PIANO {
            let anim=egui::Id::new("album_main_piano_animation");
            if self.m_piano_drawer(ctx, self.project.current_pattern, anim, egui::Id::new("album_main_piano_full")) {
                self.m_sec=SEC_PLAYLIST;
                ctx.animate_bool(anim,false);
            }
        } else if !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("m_track_sheet_open"))).unwrap_or(false) {
            self.m_clip_sheet(ctx);
        }
        self.m_step_sheet(ctx);
        let section=self.m_sec;
        if ctx.data(|d|d.get_temp::<bool>(egui::Id::new(DRUM_OPEN))).unwrap_or(false){self.m_sec=1;}
        self.m_drum_sound_sheet(ctx);
        self.m_sec=section;
        self.m_export_sheet(ctx);
        self.m_instrument_editor(ctx);
        self.album_fx_window(ctx);
        self.m_studio_project_drawer(ctx);
        self.m_studio_menu_overlay(ctx);
        // Release notes/previews even when the editor that started them has been closed.
        if let Some((until, _, _, _))=ctx.data(|d|d.get_temp::<(f64,usize,Track,Vec<u8>)>(egui::Id::new("m_piano_preview"))) {
            if ctx.input(|i|i.time)>=until { self.m_stop_note_preview(ctx); }
        }
        if !ctx.input(|i|i.pointer.primary_down()) {
            if let Some((track,pitch))=ctx.data_mut(|d| {let id=egui::Id::new("m_piano_held");let held=d.get_temp::<(Track,u8)>(id);d.remove::<(Track,u8)>(id);held}) {
                self.shared.send(Cmd::NoteOff{track,pitch});
            }
        }
        if self.m_sec!=SEC_PIANO && !self.m_clip_piano_open(ctx) {
            roll_ui::give_focus_to_roll(ctx,false);
        }
        album_popups_drop_in(ctx);
        esc_end(ctx);
        // input repaints at once by itself; the timer only keeps the playhead, the meters and live notes moving
        let sounding=self.shared.peak(crate::mixer::NUM_STRIPS).iter().any(|peak|*peak>0.0005);
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.playing(){16}else if sounding{33}else{100}));
    }

    fn album_playlist_tools(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let select_id = egui::Id::new("m_playlist_select");
        let mut select = ctx.data(|d| d.get_temp::<bool>(select_id)).unwrap_or(false);
        // in the Live Grid the digit keys launch scenes: the playlist tools keep off them
        let grid=ctx.data(|d|d.get_temp::<bool>(egui::Id::new(ALBUM_SESSION))).unwrap_or(false);
        if !grid && !ctx.wants_keyboard_input() && !roll_ui::roll_has_focus(&ctx) && !self.m_clip_piano_open(&ctx) {
            let mut clipboard = None;
            ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num1) { self.arr.tool = 0; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num2) { self.arr.tool = 1; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num3) { self.arr.tool = 2; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num4) { self.arr.tool = 3; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num5) { self.arr.tool = 4; select = false; self.arr.auto_edit = false; }
                for (key, action) in [(egui::Key::C, 0), (egui::Key::X, 1), (egui::Key::V, 2)] {
                    if input.consume_key(egui::Modifiers::CTRL, key) { clipboard = Some(action); }
                }
            });
            if esc_free(&ctx) { self.arr.sel.clear(); self.arr.sel_clip = None; }
            if let Some(action) = clipboard { self.album_clipboard(action); }
        }
        ui.horizontal(|ui| {
            let free = !select && !self.arr.auto_edit;
            for (tool, symbol, label, hint) in [
                (0, Icon::Pencil, "Рисовать", "Клавиша 1. Клик по пустому месту ставит клип, клип можно перетащить или растянуть за край"),
                (1, Icon::Scissors, "Резать", "Клавиша 2. Клик по клипу режет его по сетке"),
                (2, Icon::Hand, "Рука", "Клавиша 3. Двигать весь плейлист, клипы при этом не сдвинутся.\nВ любом режиме: зажми колёсико и веди мышь.\nShift + колесо — вбок, Ctrl + колесо — масштаб"),
                (3, Icon::Eraser, "Ластик", "Клавиша 4. Зажми кнопку мыши и води по клипам: они стираются"),
                (4, Icon::Brush, "Кисть", "Клавиша 5. Зажми кнопку мыши и води по дорожке: клипы ложатся один за другим по сетке"),
            ] {
                if mode_button(ui, symbol, label, free && self.arr.tool == tool).on_hover_text(hint).clicked() {
                    self.arr.tool = tool; select = false; self.arr.auto_edit = false;
                }
            }
            if mode_button(ui, Icon::SelectBox, "Выделить", select).on_hover_text("Выделить клипы: веди мышью, подсветятся клетки и клипы под ней").clicked() {
                select = !select; self.arr.tool = 0; self.arr.auto_edit = false;
            }
            let before = self.arr.snap;
            egui::ComboBox::from_id_salt("album_playlist_snap").height(320.0).selected_text(if ui.data(|d| d.get_temp::<bool>(egui::Id::new("album_compact_tools"))).unwrap_or(false) {
                    ru(grid_label(self.arr.snap)).to_string() } else { format!("{} · {}", ru("Grid"), ru(grid_label(self.arr.snap))) })
                .show_ui(ui, |ui| {
                    for (step, name) in GRID_VALUES.into_iter().chain([(1, "Off")]) { ui.selectable_value(&mut self.arr.snap, step, ru(name)); }
                }).response.on_hover_text("Сетка плейлиста: по ней встают, режутся и тянутся клипы.\nВыделенные клипы подгоняют под неё свой размер");
            if self.arr.snap != before { self.album_grid_changed(&ctx); }
            ui.menu_button(ru("View"), |ui| {
                let mut width = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("m_playlist_bar_width"))).unwrap_or(64.0);
                let mut height = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("m_playlist_lane_shown"))).unwrap_or(72.0);
                ui.spacing_mut().interact_size.y = 18.0;
                ui.spacing_mut().slider_width = 170.0;
                ui.label(ru("Timeline zoom"));
                ui.add(egui::Slider::new(&mut width, 28.0..=1024.0).logarithmic(true).fixed_decimals(0));
                ui.label(ru("Track height"));
                if ui.add(egui::Slider::new(&mut height, 24.0..=140.0).fixed_decimals(0)).changed() {
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_playlist_lane_height"), height));
                }
                if ui.button("Дорожки по высоте окна").clicked() {
                    ctx.data_mut(|d| d.remove::<f32>(egui::Id::new("m_playlist_lane_height")));
                }
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("m_playlist_bar_width"), width));
            });
            if ctx.input(|input| input.pointer.any_released()) { self.m_playlist_undo_step(); }
            ui.menu_button(ru("Edit"), |ui| {
                ui.set_min_width(190.0);
                for (action, label) in [(0, "Copy · Ctrl+C"), (1, "Cut · Ctrl+X"), (2, "Paste at playhead · Ctrl+V")] {
                    if ui.button(ru(label)).clicked() { self.album_clipboard(action); ui.close_menu(); }
                }
                ui.separator();
                // one click from a loop to a song, and a mix on the built-in effects
                let mut tool: Option<u8> = None;
                let mut song_style = None;
                ui.menu_button("Собрать трек из петли", |ui| {
                    ui.label(egui::RichText::new("Каждое нажатие — новый вариант (Ctrl+Z и ещё раз)").size(10.5).color(theme::DIM()));
                    for style in crate::beat_tools::Style::ALL {
                        let learned=crate::beat_tools::learn::summary(style);
                        if ui.button(style.label()).on_hover_text(format!("{}\nИстория: {learned}",style.hint())).clicked() { song_style = Some(style); tool = Some(0); }
                    }
                    ui.label(egui::RichText::new("Учится на твоих выборах: что оставляешь — выпадает чаще").size(10.0).color(theme::DIM()));
                });
                ui.menu_button("Автосведение", |ui| {
                    if ui.button("Чистый 808").on_hover_text("Шины Drums / 808 / Melody, сайдчейн от кика").clicked() { tool = Some(1); }
                    if ui.button("Рваный 808").on_hover_text("То же, плюс перегруз, фолд и клиппер на 808").clicked() { tool = Some(2); }
                });
                if ui.button("Разбор бита").on_hover_text("Темп, тональность, что на дорожках, чего нет и что не так").clicked() {
                    let text = crate::beat_tools::analyze(&self.project).join("\n");
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("beat_analysis"), text));
                    ui.close_menu();
                }
                if let Some(tool) = tool {
                    self.m_playlist_undo_step();
                    let result = match tool {
                        0 => crate::beat_tools::build_song(&mut self.project, song_style.unwrap_or(crate::beat_tools::Style::Classic)),
                        1 => crate::beat_tools::auto_mix(&mut self.project, crate::beat_tools::MixStyle::Clean),
                        _ => crate::beat_tools::auto_mix(&mut self.project, crate::beat_tools::MixStyle::Torn),
                    };
                    self.arr.msg = result.unwrap_or_else(|e| e);
                    self.m_playlist_undo_step();
                    ui.close_menu();
                }
                ui.separator();
                ui.add_enabled_ui(!self.project.arrangement.tracks.iter().any(|track| track.playlist_locked), |ui| {
                    arrangement_ui::edit_items(ui, &mut self.project, &mut self.arr);
                });
            });
        });
        ctx.data_mut(|d| d.insert_temp(select_id, select));
        // the beat analysis from Edit → Разбор бита, until it is closed
        let analysis_id = egui::Id::new("beat_analysis");
        if let Some(text) = ctx.data(|d| d.get_temp::<String>(analysis_id)) {
            let mut open = true;
            egui::Window::new("Разбор бита").open(&mut open).collapsible(false).resizable(false).default_width(420.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0)).show(&ctx, |ui| {
                    for line in text.lines() {
                        ui.label(egui::RichText::new(line).size(13.0));
                    }
                });
            if !open {
                ctx.data_mut(|d| d.remove::<String>(analysis_id));
            }
        }
    }

    /// A new grid: its lines have to be visible, and the selected clips take its size: one-shots one cell, the rest the length of
    /// their content rounded up to it.
    fn album_grid_changed(&mut self, ctx: &egui::Context) {
        let step = self.arr.snap.max(1);
        if step == 1 { return; }
        let zoom = egui::Id::new("m_playlist_bar_width");
        let cells = (TICKS_PER_BAR / step).max(1) as f32;
        ctx.data_mut(|d| {
            let width = d.get_temp::<f32>(zoom).unwrap_or(64.0);
            if width / cells < 6.0 { d.insert_temp(zoom, (cells * 8.0).min(1024.0)); }
        });
        let mut ids = self.arr.selection();
        // from the left, so a clip that moved makes room for the next one
        ids.retain(|&index| index < self.project.arrangement.clips.len());
        ids.sort_by_key(|&index| self.project.arrangement.clips[index].start);
        if ids.is_empty() {
            self.arr.msg = format!("Сетка {}. Чтобы подогнать клипы, выдели их и выбери сетку", ru(grid_label(step)));
            return;
        }
        self.m_playlist_undo_step();
        let mut changed = 0;
        for &index in &ids {
            let clip = self.project.arrangement.clips[index];
            let Some(track) = self.project.arrangement.tracks.get(clip.lane).filter(|track| !track.playlist_locked) else { continue };
            // what really sounds in the clip; a clip that was cut shorter or repeats its pattern keeps its own length
            let content = if clip.audio {
                self.project.audio_pool.get(clip.pattern).and_then(|sound| sound.data.as_deref()).map(|data| {
                    let speed = 2f32.powf((track.transpose as f32 + clip.pitch as f32) / 12.0);
                    let bpm = if clip.warp > 0.0 { clip.warp } else { self.project.bpm };
                    arrangement_ui::audio_ticks(data.mono.len() as f32 / data.rate.max(1) as f32 / speed, bpm).saturating_sub(clip.offset)
                })
            } else {
                self.project.patterns.get(clip.pattern)
                    .filter(|pattern| clip.len <= pattern.len_ticks() && !pattern.drums.iter().flatten().any(|step| step.on))
                    .and_then(|pattern| pattern.notes.iter().map(|note| note.start + note.len).max())
                    .map(|end| end.saturating_sub(clip.offset))
            };
            // a one-shot takes exactly one cell, like when it is placed
            let one_shot = clip.audio && content.is_some_and(|len| len <= TICKS_PER_BAR);
            let len = if one_shot { step } else { content.filter(|len| *len > 0).unwrap_or(clip.len).min(clip.len) };
            let start = (clip.start + step / 2) / step * step;
            let mut fitted = crate::arrangement::Clip { start, len: len.div_ceil(step).max(1) * step, ..clip };
            if !self.project.arrangement.can_place(&fitted, Some(index)) {
                // no room for a whole cell: up to the next clip
                let next = self.project.arrangement.clips.iter().enumerate()
                    .filter(|(other, next)| *other != index && next.lane == clip.lane && next.start > start).map(|(_, next)| next.start).min();
                if let Some(next) = next { fitted.len = fitted.len.min(next - start); }
            }
            if (fitted.start, fitted.len) != (clip.start, clip.len) && self.project.arrangement.can_place(&fitted, Some(index)) {
                changed += 1;
                self.project.arrangement.clips[index] = fitted;
            }
        }
        self.arr.msg = format!("Сетка {}: подогнано клипов {changed}", ru(grid_label(step)));
        if changed > 0 { self.publish_edits(); }
    }

    fn album_clipboard(&mut self, action: u8) {
        let unlocked = self.arr.selection().iter().all(|&index| self.project.arrangement.clips.get(index)
            .and_then(|clip| self.project.arrangement.tracks.get(clip.lane)).is_some_and(|track| !track.playlist_locked));
        if action == 0 || (action == 1 && unlocked) {
            let count = arrangement_ui::copy_selection(&self.project, &mut self.arr);
            self.arr.msg = format!("{count} clip(s) copied");
            if action == 1 { self.m_playlist_undo_step(); arrangement_ui::delete_selection(&mut self.project, &mut self.arr); }
        } else if action == 2 {
            self.m_playlist_undo_step();
            let at = self.shared.position.load(Ordering::Relaxed) / self.arr.snap.max(1) * self.arr.snap.max(1);
            let lane = self.arr.sel_lane;
            let count = arrangement_ui::paste_clips(&mut self.project, &mut self.arr, at, Some(lane));
            if count > 0 { self.arr.msg = format!("{count} clip(s) pasted"); }
        }
    }

    /// The bar of the Playlist, over its ruler: the arrangement, the modes and edit menus, then the program menu.
    /// The menu stays in place; a window too narrow for the rest scrolls it sideways: wheel, drag or the thin line under it.
    fn album_header(&mut self,ctx:&egui::Context) {
        let (offset_id,tools_id)=(egui::Id::new("album_header_offset"),egui::Id::new("album_header_tools_width"));
        egui::TopBottomPanel::top("album_main_header").exact_height(50.0)
            .frame(Frame::none().fill(surface_fill()).inner_margin(Margin {left:12.0,right:12.0,top:6.0,bottom:0.0})).show(ctx,|ui| {
                mobile_visuals(ui);
                ui.style_mut().always_scroll_the_only_direction=true;
                let full=ui.available_rect_before_wrap();
                let line=Rect::from_min_size(full.min,vec2(full.width(),34.0));
                let start=line.left();
                let mut right=ui.new_child(egui::UiBuilder::new().id_salt("album_header_right")
                    .max_rect(Rect::from_min_max(pos2(start,line.top()),line.max)).layout(egui::Layout::right_to_left(egui::Align::Center)));
                let mut menu=right.button("☰  Меню");
                if self.dirty() {
                    // unsaved work: a dot on the menu that holds "Save"
                    right.painter().circle_filled(menu.rect.right_top()+vec2(-7.0,7.0),3.5,AMBER);
                    menu=menu.on_hover_text("Есть несохранённые изменения · Ctrl+S");
                }
                let light=theme::ocean_light();
                if right.button(if light {"🌙"} else {"☀"}).on_hover_text(if light {"Тёмный океан"} else {"Светлый океан"}).clicked() {
                    theme::set_ocean_light(!light);
                    theme::apply_visuals(ctx);
                }
                let (can_undo,can_redo)=(!self.undo.is_empty(),!self.redo.is_empty());
                // right to left: redo first, so that undo stands before it
                let redo=right.add_enabled_ui(can_redo,|ui|header_tool(ui,Icon::Redo,"Вернуть","Redo",false,false)).inner;
                let undo=right.add_enabled_ui(can_undo,|ui|header_tool(ui,Icon::Undo,"Отменить","Undo",false,false)).inner;
                if undo {self.undo();}
                if redo {self.redo();}
                if undo || redo {self.arr.sel_clip=None;self.arr.sel.clear();self.arr.msg.clear();}
                ctx.data_mut(|d|d.insert_temp(egui::Id::new("album_compact_tools"),line.width()<1280.0));
                self.album_editor_tools(&mut right,ctx,ctx.data(|d|d.get_temp::<f32>(tools_id)).unwrap_or(0.0));
                if menu.clicked() || toolbar_requested(ctx,"Project actions") {
                    ctx.data_mut(|d|d.insert_temp(egui::Id::new("m_studio_project_drawer"),true));
                }
                let end=right.min_rect().left()-right.spacing().item_spacing.x;

                let middle=Rect::from_min_max(pos2(start,line.top()),pos2(end.max(start+40.0),line.bottom()));
                let mut area=ui.new_child(egui::UiBuilder::new().id_salt("album_header_tools").max_rect(middle));
                let mut scroll=egui::ScrollArea::horizontal().id_salt("album_header_scroll").auto_shrink([false,true])
                    .max_height(34.0).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
                if let Some(offset)=ctx.data_mut(|d|d.remove_temp::<f32>(offset_id)) {scroll=scroll.horizontal_scroll_offset(offset);}
                let out=scroll.show(&mut area,|ui| ui.horizontal(|ui| {
                    self.album_scene_tools(ui,ctx);
                    ui.separator();
                    self.album_playlist_tools(ui);
                }));
                ctx.data_mut(|d|d.insert_temp(tools_id,out.content_size.x));
                let max=(out.content_size.x-out.inner_rect.width()).max(0.0);
                if max>0.5 {
                    let row=Rect::from_min_max(pos2(middle.left(),line.bottom()+2.0),pos2(middle.right(),line.bottom()+10.0));
                    let offset=strip_scroll(ui,row,out.inner_rect,out.state.offset.x,max);
                    if (offset-out.state.offset.x).abs()>0.1 {
                        ctx.data_mut(|d|d.insert_temp(offset_id,offset));
                        ctx.request_repaint();
                    }
                }
            });
    }

    /// Drums, mixer and volume next to the program menu, laid out from the right. `tools` is the width of the rest of the bar:
    /// where the captions do not fit beside it, the icons stay.
    fn album_editor_tools(&mut self,right:&mut Ui,ctx:&egui::Context,tools:f32) {
        let width=|label:&str|right.painter().layout_no_wrap(label.to_owned(),egui::TextStyle::Button.resolve(right.style()),ink()).size().x+40.0;
        let needed=["Барабаны","Микшер","Громкость"].map(width).iter().sum::<f32>()+right.spacing().item_spacing.x*4.0;
        // one look for the whole bar: icons on the left mean icons on the right
        let compact=ctx.data(|d|d.get_temp::<bool>(egui::Id::new("album_compact_tools"))).unwrap_or(false);
        // drums, mixer and volume are icons only; the names are in the hints
        let wide=false && !compact && right.available_width()-needed>=tools;
        let automation=self.m_sec==SEC_PLAYLIST && self.arr.auto_edit;
        if header_tool(right,Icon::Automation,"Громкость","Draw volume automation",automation,wide)
            || toolbar_requested(ctx,"Draw volume automation") {self.m_toggle_automation(ctx);}
        let mixer=ctx.data(|d|d.get_temp::<bool>(egui::Id::new(MIXER_SHEET))).unwrap_or(false);
        if header_tool(right,Icon::Mixer,"Микшер","Mixer Sheet · F9",mixer,wide) {
            let bus=self.project.arrangement.tracks.get(self.arr.sel_lane).map(|t|t.output.map(|o|NUM_CH+o)
                .unwrap_or_else(||t.instrument.map_or(crate::mixer::CH_AUDIO,Track::channel))).unwrap_or(crate::mixer::NUM_STRIPS);
            ctx.data_mut(|d|{d.insert_temp(egui::Id::new(MIX_CHANNEL),bus);d.insert_temp(egui::Id::new(MIXER_SHEET),!mixer);});
        }
        let drum=ctx.data(|d|d.get_temp::<bool>(egui::Id::new(DRUM_OPEN))).unwrap_or(false);
        if header_tool(right,Icon::Steps,"Драм-рак","пэды, шаги и паттерны",drum,wide) {
            ctx.data_mut(|d|d.insert_temp(egui::Id::new(DRUM_OPEN),!drum));
        }
        right.add_space(8.0);
        self.album_view_switch(right,ctx);
    }

    /// The mixer under the session is the node mixer itself: the same project, so every wire is the same as in the main one.
    fn album_session_mixer(&mut self,ui:&mut Ui) {
        let top=ui.cursor().top();
        ui.painter().hline(ui.clip_rect().x_range(),top,Stroke::new(1.0,surface_edge()));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (mark,_)=ui.allocate_exact_size(vec2(4.0,16.0),Sense::hover());
            ui.painter().rect_filled(mark,2.0,p_accent());
            ui.label(RichText::new("Микшер · Ноды").size(fs(14.0)).color(ink()));
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new("тот же микшер, что и в плейлисте: провода общие").size(fs(11.0)).color(muted())).selectable(false));
        });
        ui.add_space(4.0);
        self.album_node_board(ui,"album_session_node_scroll");
    }

    /// The slider of the two views: the Playlist (the song in time) and the Session (clips to launch, as in Ableton).
    fn album_view_switch(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        let id=egui::Id::new(ALBUM_SESSION);
        let session=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
        let (w,h)=(78.0,ui.spacing().interact_size.y);
        let (rect,_)=ui.allocate_exact_size(vec2(w*2.0+6.0,h),Sense::hover());
        let p=ui.painter();
        p.rect_filled(rect,rr(10.0),theme::INSET().gamma_multiply(0.8));
        p.rect_stroke(rect,rr(10.0),Stroke::new(1.0,surface_edge()));
        let x=ctx.animate_value_with_time(id.with("thumb"),if session {1.0} else {0.0},0.14);
        let cell=|i:usize|Rect::from_min_size(rect.min+vec2(3.0+w*i as f32,3.0),vec2(w,h-6.0));
        let thumb=Rect::from_min_size(rect.min+vec2(3.0+w*x,3.0),vec2(w,h-6.0));
        p.rect_filled(thumb,rr(8.0),p_accent());
        let mut pick=None;
        for (i,(label,tip)) in [("Плейлист","Песня по времени · Tab"),("Live Grid","Запуск клипов, сцен и паттернов вживую · Tab")].into_iter().enumerate() {
            let hit=ui.interact(cell(i),id.with(i),Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
            let on=(i==1)==session;
            ui.painter().text(cell(i).center(),Align2::CENTER_CENTER,label,FontId::proportional(fs(13.0)),if on {on_accent()} else {ink()});
            if hit.clicked() {pick=Some(i==1);}
        }
        if let Some(v)=pick {ctx.data_mut(|d|d.insert_temp(id,v));}
    }

    /// Arrangement list, its options and "+". Returns what to do with the arrangements: 0 open, 1 new, 2 duplicate.
    fn album_scene_tools(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        let options_id=egui::Id::new("m_studio_menu_overlay");
        let options_open=ctx.data(|d|d.get_temp::<bool>(options_id))==Some(true);
        // Options, Plugins and Visual live in one drop-down
        let plugins_open=ctx.data(|d|d.get_temp::<bool>(egui::Id::new("m_plugin_picker_open")))==Some(true);
        let lit=options_open || plugins_open || self.album_visual_on(ctx);
        let menu=egui::Id::new("album_panels_menu");
        let button=ui.add(state_button("Панели",lit)).on_hover_text("Опции плейлиста и визуал");
        if button.clicked() {ui.memory_mut(|m|m.toggle_popup(menu));}
        egui::popup::popup_below_widget(ui,menu,&button,egui::PopupCloseBehavior::CloseOnClickOutside,|ui| {
            ui.set_min_width(170.0);
            if ui.selectable_label(options_open,"Опции  ·  Ctrl+Alt+O").clicked() {
                ctx.data_mut(|d| {if options_open {d.remove::<bool>(options_id);}else{d.insert_temp(options_id,true);}});
                ui.memory_mut(|m|m.close_popup());
            }
            // plugins are in the Browser ("Плагины"); the picker still opens from a track's +
            ui.menu_button("Визуал",|ui| self.album_visual_menu(ui));
        });
        self.album_plugin_picker(ctx);
        self.album_notes_panel(ctx);
    }

    /// The latest program or playlist message: a still line of text across the window, right above the player.
    /// It always takes the same place, so nothing moves when a message comes. After a few seconds the text goes quiet;
    /// an error stays bright until it is dismissed.
    fn album_message_line(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new("album_notice");
        let now=ctx.input(|i|i.time);
        let mut notice=ctx.data(|d|d.get_temp::<Notice>(id)).unwrap_or_default();
        if self.arr.msg!=notice.seen_msg {
            if self.arr.msg.is_empty() && notice.text==notice.seen_msg {notice.text.clear();}
            notice.seen_msg.clone_from(&self.arr.msg);
            if !self.arr.msg.is_empty() {notice.show(&self.arr.msg,now);}
        }
        if self.status!=notice.seen_status {
            notice.seen_status.clone_from(&self.status);
            let text=self.status.trim();
            if !text.is_empty() && !text.starts_with("Audio:") && text!=notice.text {notice.show(text,now);}
        }
        if notice.error && notice.at==now && !notice.text.is_empty() {self.action_sound(crate::Chime::Error);}
        let line=egui::TopBottomPanel::bottom("album_message_line").exact_height(24.0).resizable(false)
            .frame(Frame::none().fill(p_bg()).inner_margin(Margin::symmetric(12.0,0.0))).show(ctx,|ui| {
                if notice.text.is_empty() {return;}
                let age=(now-notice.at) as f32;
                let fresh=notice.error || age<6.0;
                if !notice.error && fresh {ctx.request_repaint_after(std::time::Duration::from_secs_f32(6.05-age));}
                let mark=if notice.error {theme::WARN()} else if fresh {p_accent()} else {muted().gamma_multiply(0.5)};
                let color=if notice.error {theme::WARN()} else if fresh {ink()} else {muted()};
                ui.horizontal_centered(|ui| {
                    let (dot,_)=ui.allocate_exact_size(vec2(6.0,6.0),Sense::hover());
                    ui.painter().circle_filled(dot.center(),3.0,mark);
                    if notice.error && ui.add(egui::Button::new(RichText::new("×").size(fs(14.0))).frame(false)).on_hover_text("Скрыть").clicked() {
                        // clearing the source lets the same message appear again the next time it happens
                        if self.status.trim()==notice.text {self.status.clear();}
                        self.arr.msg.clear();
                        notice.text.clear();
                        return;
                    }
                    let missing=notice.text.matches(" not loaded: ").count();
                    let (text,details)=if missing>0 {
                        (format!("Не найдены звуки: {missing}"),Some(notice.text.trim_start_matches("Opened with warnings: ").replace("; ","\n\n")))
                    } else {(lang::ru_message(&notice.text),None)};
                    let line=ui.add(egui::Label::new(RichText::new(text).size(fs(12.0)).color(color)).truncate());
                    if let Some(details)=details {line.on_hover_text(details);}
                });
            });
        ctx.data_mut(|d|d.insert_temp(id,notice));
        ctx.data_mut(|d|d.insert_temp(egui::Id::new("album_work_bottom"),line.response.rect.top()));
        self.album_clip_bar(ctx,line.response.rect.top());
    }

    /// The tools of the selected clips: a bar just above the message line, under the middle of the Playlist.
    fn album_clip_bar(&mut self,ctx:&egui::Context,bottom:f32) {
        let selection=self.arr.selection();
        if selection.is_empty() || selection.iter().any(|&index|index>=self.project.arrangement.clips.len()) {return;}
        let pass=ctx.cumulative_pass_nr();
        if let [index]=selection[..] {
            if ctx.data(|d|d.get_temp::<(u64,usize)>(egui::Id::new(CLIP_BLOCKS))).is_some_and(|(at,shown)|shown==index && at+1>=pass) {return;}
        }
        let centre=ctx.data(|d|d.get_temp::<(Rect,Rect)>(egui::Id::new("album_clip_anchor")))
            .map_or(ctx.screen_rect().center().x,|anchor|anchor.1.center().x);
        egui::Area::new(egui::Id::new("album_clip_bar")).order(egui::Order::Middle)
            .pivot(Align2::CENTER_BOTTOM).fixed_pos(pos2(centre,bottom-32.0)).show(ctx,|ui| {
                mobile_visuals(ui);
                Frame::none().fill(surface_fill()).stroke(Stroke::new(1.0,surface_edge())).rounding(rr(12.0))
                    .inner_margin(Margin::same(4.0)).show(ui,|ui| ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x=4.0;
                        self.album_clip_tools(ui,ctx);
                    }));
            });
    }

    fn album_fx_window(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new("album_fx_modal");
        let Some((bus,index))=ctx.data(|d|d.get_temp::<(usize,usize)>(id))else{return;};
        let chain=if bus==NUM_INSERTS{&mut self.project.master_chain}else if let Some(chain)=self.project.insert_fx.get_mut(bus){chain}else{return;};
        let Some(slot)=chain.get_mut(index).filter(|s|!s.empty)else{ctx.data_mut(|d|d.remove::<(usize,usize)>(id));return;};
        let mut open=!esc_layer(ctx,id);
        egui::Window::new(slot.title()).id(id).order(egui::Order::Foreground).open(&mut open).movable(true).resizable(true).default_size(vec2(640.0,430.0)).collapsible(false).show(ctx,|ui| {
            ui.set_opacity(album_popup_progress(ctx, id.with("entrance")));
            mobile_visuals(ui);plugin_ui::plugin_grid(ui,slot);
        });
        if !open{ctx.data_mut(|d|d.remove::<(usize,usize)>(id));}
    }

    pub(super) fn album_pc_piano(&mut self,ui:&mut Ui,pattern:usize,full_id:egui::Id,full:bool)->bool {
        if pattern>=self.project.patterns.len(){return true;}
        let ctx=ui.ctx().clone();
        let mut close=false;
        // Escape first clears the selected notes, then closes the editor.
        let esc=esc_layer(&ctx,egui::Id::new("m_piano_drawer"));
        let esc_close=esc && self.roll.selected.is_empty();
        if esc_now(&ctx)==Some(true) && (!esc || esc_close) {
            ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Escape));
        }
        ui.horizontal_wrapped(|ui| {
            let lane=self.arr.sel_lane;
            let name=self.project.arrangement.tracks.get(lane).map(|t|t.name.chars().take(24).collect::<String>()).unwrap_or_default();
            ui.label(RichText::new(format!("Пиано-ролл · {name}")).size(fs(17.0)).strong().color(ink()));
            if let Some(track)=self.project.arrangement.tracks.get_mut(lane) {
                toggle_button(ui,&mut track.mute,"M").on_hover_text(ru("Mute the track"));
                toggle_button(ui,&mut track.solo,"S").on_hover_text(ru("Solo the track"));
                toggle_button(ui,&mut track.arm,"Запись").on_hover_text(ru("Arm for recording"));
            }
            ui.separator();
            // the dock plays the song; this one loops only the clip being edited (stop is the dock's)
            let playing=self.m_transport_playing(&ctx);
            if ui.add(state_button(if playing {"❚❚ Пауза"} else {"▶ Клип по кругу"},playing))
                .on_hover_text("Играть только этот клип по кругу, пока правишь ноты").clicked(){
                if playing{self.m_pause(&ctx);}
                else{self.m_start_playback(&ctx,false,pattern,true);}
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {
                close=close_button(ui);
                if ui.button(ru(if full{"Restore"}else{"Full view"})).clicked(){ctx.data_mut(|d|d.insert_temp(full_id,!full));}
                self.album_piano_widget_button(ui);
            });
        });
        let edited=self.arr.sel_clip.filter(|&i|self.project.arrangement.clips.get(i).is_some_and(|c|!c.audio && c.pattern==pattern));
        if let Some(index)=edited {
            let clips=self.project.arrangement.clips.len();
            if self.album_clip_blocks(ui,&ctx,index,false) && self.project.arrangement.clips.len()<clips {close=true;}
        }
        ui.separator();
        self.project.current_pattern=pattern;
        let lane=self.arr.sel_lane;
        self.roll.lane=lane;
        let instrument=self.project.arrangement.tracks.get(lane).and_then(|t|t.instrument);
        self.roll.lock_track=instrument.is_some();
        self.roll.audible=instrument.is_some();
        if let Some(track)=instrument{self.roll.track=track;self.live_track=track;}
        let init=egui::Id::new("album_pc_piano_pattern");
        if ctx.data(|d|d.get_temp::<usize>(init))!=Some(pattern){
            self.roll.tool=roll_ui::Tool::Draw;
            self.roll.show_more=true;
            ctx.data_mut(|d|d.insert_temp(init,pattern));
        }
        self.roll.compact=false;
        self.album_piano_with_widgets(ui, pattern);
        if let Some(lane)=self.roll.switch_to.take().filter(|&lane|lane<self.project.arrangement.tracks.len()){
            if self.project.arrangement.tracks[lane].kind==crate::arrangement::TrackKind::Midi {
                self.arr.sel_lane=lane;
                self.arr.sel_clip=None;
                self.project.current_pattern=self.project.lane_pattern(lane);
                self.m_sec=SEC_PIANO;
                ctx.data_mut(|d|d.remove::<usize>(egui::Id::new("m_clip_sheet_selection")));
            }
        }
        close|=esc_close;
        if close{self.roll.stop_preview(&self.shared);roll_ui::give_focus_to_roll(&ctx,false);}
        close
    }

    fn album_dock(&mut self,ctx:&egui::Context) {
        let dock=egui::TopBottomPanel::bottom("album_dock").exact_height(60.0)
            .frame(Frame::none().fill(surface_fill()).inner_margin(Margin::symmetric(10.0,8.0))).show(ctx,|ui| {
                mobile_visuals(ui);
                ui.horizontal(|ui| {
                    self.album_record_controls(ui,ctx);
                    let playing=self.m_transport_playing(ctx);
                    if studio_icon(ui,40.0,if playing{Icon::Pause}else{Icon::Play},true,"Play / Pause · Space").clicked(){self.m_toggle_play(ctx);}
                    self.m_dock_transport_buttons(ui,ctx);
                    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
                    self.album_screen_controls(ui);
                    #[cfg(any(target_os = "android", target_arch = "wasm32"))]
                    self.album_notes_button(ui);
                    ui.add_space(10.0);
                    // the right end: tempo, metronome, time, meter with the master level, load
                    let width=(ui.available_width()-680.0).max(60.0);
                    self.album_seek_bar(ui,ctx,width);
                    ui.add_space(8.0);
                    let tick=self.shared.position.load(Ordering::Relaxed);
                    let seconds=tick as f64 / crate::sequencer::PPQ as f64 * 60.0 / self.project.bpm as f64;
                    ui.label(RichText::new(format!("{:02}:{:02}.{:02}",seconds as u64/60,seconds as u64%60,(seconds.fract()*100.0)as u64)).monospace().size(fs(16.0)));
                    let peak=self.shared.peak(crate::mixer::NUM_STRIPS);
                    album_stereo_meter(ui,peak,100.0,26.0);
                    self.album_output_switch(ui,ctx);
                    self.album_dock_right(ui,ctx);
                });
            });
        self.album_count_in_tick(ctx);
        let pass=ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("m_studio_transport_rect"),dock.response.rect);
            d.insert_temp(egui::Id::new(PLAYLIST_DOCK_PASS),pass);
        });
    }

    /// The sound output on the dock: its name, and a click lists the outputs to switch to at once, playing on.
    fn album_output_switch(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        use crate::ui::device_prefs::{short_name,DevicePrefs};
        // once: the output picked by hand last time, with its rate and buffer
        let applied=egui::Id::new("album_device_prefs_applied");
        if !ctx.data(|d|d.get_temp::<bool>(applied).unwrap_or(false)) {
            ctx.data_mut(|d|d.insert_temp(applied,true));
            let prefs=DevicePrefs::load();
            if let Some(name)=prefs.pinned.clone().filter(|name|self.audio.devices.contains(name) && *name!=self.audio.device_name) {
                self.album_switch_output(&name);
            }
        }
        // the sound moved by itself (a device plugged in or out): say where it went
        let last=egui::Id::new("album_last_output");
        let now_name=self.audio.device_name.clone();
        if let Some(before)=ctx.data(|d|d.get_temp::<String>(last)) {
            if before!=now_name && !now_name.is_empty() {
                self.status=format!("Звук теперь идёт в «{}»",short_name(&now_name));
                self.dev_sel=now_name.clone();
            }
        }
        ctx.data_mut(|d|d.insert_temp(last,now_name.clone()));
        let mut shown=short_name(&now_name);
        if shown.is_empty() {shown="Нет звука".into();}
        if shown.chars().count()>16 {shown=shown.chars().take(15).collect::<String>()+"…";}
        let color=if self.audio.error.is_some() {RED} else {ink()};
        let button=ui.add(egui::Button::new(RichText::new(format!("♪ {shown}")).size(fs(11.0)).color(color)).min_size(vec2(118.0,26.0)))
            .on_hover_text(format!("Выход звука: {}\nКлик: выбрать другое устройство",if now_name.is_empty() {"нет"} else {now_name.as_str()}));
        let popup=ui.make_persistent_id("album_output_popup");
        if button.clicked() {
            self.audio.refresh_devices();
            ui.memory_mut(|m|m.toggle_popup(popup));
        }
        let mut pick:Option<Option<String>>=None;
        let mut settings=false;
        egui::popup::popup_above_or_below_widget(ui,popup,&button,egui::AboveOrBelow::Above,egui::PopupCloseBehavior::CloseOnClickOutside,|ui| {
            ui.set_min_width(280.0);
            ui.label(RichText::new("Выход звука").strong());
            let follow=self.audio.pinned.is_none();
            if ui.add(egui::SelectableLabel::new(follow,"Как в Windows · само переключается")).on_hover_text("Звук идёт туда, куда Windows: вставил наушники — переключился на них").clicked() {pick=Some(None);}
            ui.separator();
            for name in self.audio.devices.clone() {
                let on=!follow && name==self.audio.device_name;
                let here=name==self.audio.device_name;
                let text=if here {format!("{} ·  сейчас",short_name(&name))} else {short_name(&name)};
                if ui.add(egui::SelectableLabel::new(on,text)).on_hover_text(&name).clicked() {pick=Some(Some(name));}
            }
            ui.separator();
            match &self.audio.error {
                Some(error)=>{ui.colored_label(RED,error);}
                None=>{
                    let ms=self.audio.buffer_frames as f32/self.audio.sample_rate.max(1) as f32*1000.0;
                    ui.label(RichText::new(format!("{} Гц · буфер {} ({:.0} мс)",self.audio.sample_rate,self.audio.buffer_frames,ms)).size(fs(11.0)).color(muted()));
                }
            }
            ui.label(RichText::new("Выбранное устройство запоминается со своей частотой и буфером; выдернул — звук уйдёт на другое, вставил — вернётся").size(fs(10.5)).color(muted()));
            settings=ui.button("Все настройки звука…").clicked();
        });
        if let Some(choice)=pick {
            ui.memory_mut(|m|m.close_popup());
            match choice {
                Some(name)=>self.album_switch_output(&name),
                None=>{
                    self.audio.follow_system();
                    self.dev_sel=self.audio.device_name.clone();
                    self.rate_sel=self.audio.sample_rate;
                    let mut prefs=DevicePrefs::load();
                    prefs.pinned=None;
                    prefs.save();
                }
            }
        }
        if settings {ui.memory_mut(|m|m.close_popup());self.show_audio=true;}
    }

    /// Plays on through `name`, with the rate and buffer it had last time, and keeps it as the chosen output.
    pub(in crate::ui) fn album_switch_output(&mut self,name:&str) {
        use crate::ui::device_prefs::DevicePrefs;
        let playing=self.shared.playing.load(Ordering::Relaxed);
        let position=self.shared.position.load(Ordering::Relaxed);
        let mut prefs=DevicePrefs::load();
        let (rate,buffer)=prefs.settings(name);
        let buffer=if buffer==0 {self.buffer_sel} else {buffer};
        self.audio.open_pinned(name,rate,buffer);
        self.dev_sel=name.to_string();
        self.rate_sel=self.audio.sample_rate;
        if buffer>0 {self.buffer_sel=buffer;}
        prefs.pinned=self.audio.pinned.clone();
        if self.audio.error.is_none() {prefs.remember(name,self.audio.sample_rate,buffer);}
        prefs.save();
        if playing && self.audio.error.is_none() {self.shared.send(Cmd::PlayFrom(position));}
    }

    /// The right end of the dock: master level, tempo (drag, click to type, Tap), 4/4, metronome with count-in, load.
    fn album_dock_right(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        // track freezes asked for in the "+" menu of a track: started and finished here, once a frame
        self.track_freeze_jobs(ctx);
        // master level: a small rail next to the meter
        let mut master=self.project.master_volume;
        let hit=rail_slider(ui,&mut master,0.0,1.0,vec2(64.0,26.0),p_accent(),false)
            .on_hover_text(format!("Громкость мастера · {:+.1} dB",crate::ui::widgets::db(master)));
        if hit.changed() || (master-self.project.master_volume).abs()>1e-6 {
            self.project.master_volume=master;
            self.publish_edits();
        }
        if hit.double_clicked() {self.project.master_volume=0.65;self.publish_edits();}
        ui.add_space(6.0);
        // tempo: drag up/down or sideways, double click to type; Tap beside it
        let before=self.project.bpm;
        ui.add(egui::DragValue::new(&mut self.project.bpm).range(40.0..=300.0).speed(0.3).max_decimals(1).suffix(" BPM"))
            .on_hover_text("Темп: тяни мышью или дважды кликни и впиши");
        let tap_id=egui::Id::new("album_tap_tempo");
        if ui.add(egui::Button::new(RichText::new("Tap").size(fs(11.0))).min_size(vec2(34.0,26.0)))
            .on_hover_text("Стучи в ритм: темп по последним ударам").clicked() {
            let now=ui.input(|i|i.time);
            let mut taps=ctx.data(|d|d.get_temp::<Vec<f64>>(tap_id)).unwrap_or_default();
            if taps.last().is_some_and(|&t|now-t>2.0) {taps.clear();}
            taps.push(now);
            if taps.len()>6 {taps.remove(0);}
            if taps.len()>=2 {
                let span=(taps[taps.len()-1]-taps[0])/(taps.len()-1) as f64;
                if span>0.0 {self.project.bpm=((60.0/span) as f32).clamp(40.0,300.0).round();}
            }
            ctx.data_mut(|d|d.insert_temp(tap_id,taps));
        }
        if (self.project.bpm-before).abs()>1e-6 {self.publish_edits();}
        ui.label(RichText::new("4/4").size(fs(12.0)).color(muted())).on_hover_text("Размер такта");
        // metronome; the count-in is in its right-click menu
        let on=self.project.metronome;
        let met=ui.add(state_button("♩",on).min_size(vec2(30.0,26.0)))
            .on_hover_text(if count_in_on() {"Метроном · правый клик: отсчёт 1 такт перед записью (вкл)"} else {"Метроном · правый клик: отсчёт перед записью (выкл)"});
        if met.clicked() {self.project.metronome=!on;self.publish_edits();}
        met.context_menu(|ui| {
            let mut c=count_in_on();
            if ui.checkbox(&mut c,"Отсчёт 1 такт перед записью").changed() {set_count_in(c);}
        });
        // load of the sound: how much of each buffer's time the engine takes
        let load=f32::from_bits(self.shared.cpu.load(Ordering::Relaxed)).clamp(0.0,999.0);
        let (rect,resp)=ui.allocate_exact_size(vec2(40.0,26.0),Sense::hover());
        let color=if load>85.0 {Color32::from_rgb(235,80,80)} else if load>60.0 {Color32::from_rgb(240,180,60)} else {muted()};
        let p=ui.painter();
        let bar=Rect::from_min_size(pos2(rect.left(),rect.bottom()-4.0),vec2(rect.width(),3.0));
        p.rect_filled(bar,1.5,theme::INSET());
        p.rect_filled(Rect::from_min_size(bar.min,vec2(bar.width()*(load/100.0).min(1.0),bar.height())),1.5,color);
        p.text(pos2(rect.center().x,rect.top()+9.0),Align2::CENTER_CENTER,format!("{:.0}%",load),FontId::proportional(fs(11.0)),color);
        // overloads: a buffer that took (nearly) all its time may have clicked; a red dot stays for a few seconds after one
        let count=self.shared.overloads.load(Ordering::Relaxed);
        let seen_id=egui::Id::new("dock_overloads_seen");
        let (seen,at)=ctx.data(|d|d.get_temp::<(u32,f64)>(seen_id)).unwrap_or((count,f64::NEG_INFINITY));
        let now=ctx.input(|i|i.time);
        let at=if count!=seen {now} else {at};
        ctx.data_mut(|d|d.insert_temp(seen_id,(count,at)));
        let fresh=now-at<4.0;
        if fresh {
            p.circle_filled(pos2(rect.right()-3.0,rect.top()+3.0),3.5,Color32::from_rgb(235,80,80));
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let hint="Нагрузка звука: сколько времени движок тратит на каждый кусок звука. Выше 85% — возможны щелчки";
        if count>0 {
            resp.on_hover_text(format!("{hint}\n\nПерегрузок с запуска: {count}{}. Помогает заморозка тяжёлых дорожек (меню «+» дорожки) или буфер побольше в «Звук и MIDI»",
                if fresh {" (только что)"} else {""}));
        } else {
            resp.on_hover_text(hint);
        }
        if self.m_transport_playing(ctx) {ctx.request_repaint_after(std::time::Duration::from_millis(250));}
    }

    /// Recording with a count-in: one bar of metronome first, the recording itself starts on the next bar.
    pub(super) fn album_count_in_tick(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(COUNT_IN);
        let Some((target,metronome_before))=ctx.data(|d|d.get_temp::<(u32,bool)>(id)) else {return};
        if !self.m_transport_playing(ctx) {
            self.project.metronome=metronome_before;
            self.publish_edits();
            ctx.data_mut(|d|d.remove::<(u32,bool)>(id));
            self.status="Отсчёт отменён".into();
            return;
        }
        let at=self.shared.position.load(Ordering::Relaxed);
        if at>=target {
            self.project.metronome=metronome_before;
            self.publish_edits();
            ctx.data_mut(|d|d.remove::<(u32,bool)>(id));
            self.record=true;
            let lane=self.arr.sel_lane.min(self.project.arrangement.tracks.len().saturating_sub(1));
            self.status=format!("Пишу MIDI на «{}»: играй",self.project.arrangement.tracks[lane].name);
        } else {
            let beats=(target-at).div_ceil(crate::sequencer::PPQ);
            self.status=format!("Отсчёт… {beats}");
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
    }

    /// Song position: click or drag to move the playhead; bar ticks along the track.
    fn album_seek_bar(&mut self,ui:&mut Ui,ctx:&egui::Context,width:f32) {
        let bars=self.m_studio_transport_bars().max(1);
        let total=(bars*TICKS_PER_BAR).max(1);
        let (rect,resp)=ui.allocate_exact_size(vec2(width,28.0),Sense::click_and_drag());
        let track=Rect::from_center_size(rect.center(),vec2(rect.width()-12.0,6.0));
        let tick=self.playhead_tick(ui.ctx()).min(total);
        let mut frac=tick as f32/total as f32;
        if let Some(p)=resp.interact_pointer_pos(){
            if resp.dragged()||resp.clicked(){
                frac=((p.x-track.left())/track.width()).clamp(0.0,1.0);
                let target=((frac*total as f32) as u32).min(total.saturating_sub(1));
                // snap to a beat so the playhead lands on the grid
                let beat=TICKS_PER_BAR/4;
                self.m_seek(ctx,target/beat*beat);
            }
        }
        let painter=ui.painter();
        painter.rect_filled(track,3.0,p_bg());
        painter.rect_stroke(track,3.0,Stroke::new(1.0,muted().gamma_multiply(0.4)));
        let step=((bars as f32/(track.width()/24.0)).ceil() as u32).max(1);
        for bar in (0..=bars).step_by(step as usize){
            let x=track.left()+track.width()*bar as f32/bars as f32;
            painter.line_segment([pos2(x,track.bottom()+2.0),pos2(x,track.bottom()+5.0)],Stroke::new(1.0,muted().gamma_multiply(0.6)));
        }
        let x=track.left()+track.width()*frac;
        painter.rect_filled(Rect::from_min_max(track.min,pos2(x,track.max.y)),3.0,p_accent());
        let hot=resp.hovered()||resp.dragged();
        painter.circle_filled(pos2(x,track.center().y),if hot{8.0}else{6.5},p_accent());
        painter.circle_stroke(pos2(x,track.center().y),if hot{8.0}else{6.5},Stroke::new(1.5,Color32::WHITE.gamma_multiply(0.8)));
        resp.on_hover_text(format!("Такт {} / {bars}",tick/TICKS_PER_BAR+1));
    }

    /// A floating bar next to the first selected clip: above it, or below when there is no room.
    /// What can be done with the selected clips.
    fn album_clip_tools(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        let selection=self.arr.selection();
        if selection.is_empty() || selection.iter().any(|&index|index>=self.project.arrangement.clips.len()) {return;}
        let free=selection.iter().all(|&index|self.project.arrangement.tracks.get(self.project.arrangement.clips[index].lane)
            .is_some_and(|track|!track.playlist_locked));
        if let [index]=selection[..] {
            let clip=self.project.arrangement.clips[index];
            if !self.is_drum_clip(index) {
                // one clip: its tools live in its editor, the bar only opens it
                let (icon,caption,hint)=if clip.audio {(Icon::Settings,"Клип","Открыть редактор клипа")} else {(Icon::Keys,"Ноты","Открыть ноты клипа")};
                if column_tool(ui,icon,caption,hint,false,true) {self.m_open_playlist_clip(ctx,index);}
                if !clip.audio && column_tool(ui,Icon::Settings,"Клип","Настройки клипа справа",false,true) {
                    ctx.data_mut(|d|{d.insert_temp(egui::Id::new(MIDI_CLIP_SIDEBAR),index);d.insert_temp(egui::Id::new("m_track_sheet_open"),false);});
                }
                return;
            }
            if column_tool(ui,Icon::Steps,"Пэды","Открыть клип в драм-раке",false,free) {
                self.project.current_pattern=clip.pattern;
                ctx.data_mut(|d|d.insert_temp(egui::Id::new(DRUM_OPEN),true));
            }
            if column_tool(ui,Icon::Tracks,"По дорожкам","Каждый пэд на свою MIDI-дорожку",false,free && self.drum_clip_pads(index).len()>1) {
                self.drum_split_pads(index);
                return;
            }
            if column_tool(ui,Icon::Wave,"В аудио","Свести клип в аудиодорожку",false,free) {
                self.m_stop(ctx);
                ctx.data_mut(|d|d.insert_temp(egui::Id::new("render_selection_job"),vec![index]));
            }
            let step=self.arr.snap.max(1);
            for (symbol,caption,label,len) in [
                (Icon::Plus,"Длиннее","Extend clip",clip.len.saturating_add(step)),
                (Icon::Minus,"Короче","Shorten clip",clip.len.saturating_sub(step).max(1)),
            ] {
                if column_tool(ui,symbol,caption,label,false,free && self.album_clip_fits(index,len)) {self.album_clip_resize(index,len);}
            }
        }
        if selection.iter().any(|&index|self.project.arrangement.clips[index].audio)
            && column_tool(ui,Icon::Keys,"В MIDI","Собрать выделенные звуки в один MIDI-клип",false,free) {
            self.album_clips_to_midi(&selection);
            return;
        }
        if free && selection.iter().any(|&index|arrangement_ui::has_tone(&self.project,&self.project.arrangement.clips[index])) {
            for (symbol,caption,hint,d) in [
                (Icon::PitchDown,"Тон −","На полтона ниже · Shift+↓ (октава Ctrl+↓)",-1),
                (Icon::PitchUp,"Тон +","На полтона выше · Shift+↑ (октава Ctrl+↑)",1),
            ] {
                if column_tool(ui,symbol,caption,hint,false,true) {self.album_clip_tone(&selection,d);}
            }
        }
        if free && arrangement_ui::mergeable(&self.project,&selection)
            && column_tool(ui,Icon::SelectBox,"Объединить","Собрать выделенные MIDI-клипы дорожки в один · Ctrl+J",false,true) {
            self.album_clips_merge();
            return;
        }
        if column_tool(ui,Icon::CloneClips,"Дубль","Clone clips",false,free) {self.album_clips_duplicate(ctx);}
        if column_tool(ui,Icon::Trash,"Удалить","Delete selected clip · Delete",false,free) {self.album_clips_delete(ctx);}
    }

    fn album_clip_fits(&self,index:usize,len:u32)->bool {
        let clip=self.project.arrangement.clips[index];
        len!=clip.len && self.project.arrangement.can_place(&crate::arrangement::Clip {len,..clip},Some(index))
    }

    fn album_clip_resize(&mut self,index:usize,len:u32) {
        self.m_playlist_undo_step();
        self.project.arrangement.clips[index].len=len;
    }

    fn album_clip_tone(&mut self,selection:&[usize],d:i32) {
        self.m_playlist_undo_step();
        arrangement_ui::transpose_clips(&mut self.project,selection,d);
    }

    fn album_clips_to_midi(&mut self,selection:&[usize]) {
        self.m_playlist_undo_step();
        match crate::bounce::audio_clips_to_midi(&mut self.project,selection) {
            Ok((lane,notes))=>{
                self.arr.sel.clear();
                self.arr.sel_lane=lane;
                self.arr.sel_clip=self.project.arrangement.clips.iter().position(|clip|clip.lane==lane);
                self.action_sound(crate::Chime::Done);
                self.arr.msg=format!("Готово: нот {notes}, дорожка «{}»",self.project.arrangement.tracks[lane].name);
                self.publish_edits();
            }
            Err(error)=>self.arr.msg=error,
        }
    }

    fn album_clips_duplicate(&mut self,ctx:&egui::Context) {
        self.m_playlist_undo_step();
        self.arr.msg.clear();
        arrangement_ui::duplicate_selection(&mut self.project,&mut self.arr);
        if let Some(clip)=self.arr.sel_clip.and_then(|index|self.project.arrangement.clips.get(index)) {
            ctx.data_mut(|d|d.insert_temp(egui::Id::new("m_playlist_reveal_tick"),clip.start));
        }
    }

    /// the selected MIDI clips of a track become one clip
    pub(in crate::ui) fn album_clips_merge(&mut self) {
        let ids=self.arr.selection();
        if !arrangement_ui::mergeable(&self.project,&ids) {
            self.arr.msg="Выдели два или больше MIDI-клипа на одной дорожке".into();
            return;
        }
        self.m_playlist_undo_step();
        let (made,msg)=arrangement_ui::merge_clips(&mut self.project,&ids);
        self.arr.sel.clear();
        if made>0 {
            let len=self.project.arrangement.clips.len();
            for index in len-made..len {self.arr.sel.insert(index);}
            self.arr.sel_clip=Some(len-1);
            if let Some(clip)=self.project.arrangement.clips.last() {self.arr.sel_lane=clip.lane;self.project.current_pattern=clip.pattern;}
        } else {
            self.arr.sel_clip=None;
        }
        self.status=msg.clone();
        self.arr.msg=msg;
    }

    fn album_clips_delete(&mut self,ctx:&egui::Context) {
        self.m_playlist_undo_step();
        arrangement_ui::delete_selection(&mut self.project,&mut self.arr);
        self.arr.sel_clip=None;self.arr.sel.clear();
        ctx.data_mut(|d|d.remove::<usize>(egui::Id::new("m_clip_sheet_selection")));
    }

    /// The tools of one clip inside its editor, in blocks: length, tone, the clip itself. True when a clip was added or removed.
    fn album_clip_blocks(&mut self,ui:&mut Ui,ctx:&egui::Context,index:usize,stacked:bool)->bool {
        let Some(clip)=self.project.arrangement.clips.get(index).copied()else{return false;};
        let pass=ctx.cumulative_pass_nr();
        ctx.data_mut(|d|d.insert_temp(egui::Id::new(CLIP_BLOCKS),(pass,index)));
        let free=self.project.arrangement.tracks.get(clip.lane).is_some_and(|track|!track.playlist_locked);
        let before=self.project.arrangement.clips.len();
        let selection=[index];
        let step=self.arr.snap.max(1);
        let mut blocks=|ui:&mut Ui,app:&mut Self| {
            // an audio clip has the «Длина» and «Высота» knobs in its sound panel: no second set of buttons for it
            if !clip.audio {block(ui,"Длина",stacked,|ui| {
                for (label,len) in [("− Короче",clip.len.saturating_sub(step).max(1)),("+ Длиннее",clip.len.saturating_add(step))] {
                    if ui.add_enabled(free && app.album_clip_fits(index,len),egui::Button::new(label)).on_hover_text("На шаг сетки").clicked() {app.album_clip_resize(index,len);}
                }
            });}
            if !clip.audio {block(ui,"Тон",stacked,|ui| {
                let tone=free && arrangement_ui::has_tone(&app.project,&clip);
                if ui.add_enabled(tone,egui::Button::new(" − ")).on_hover_text("На полтона ниже · Shift+↓").clicked() {app.album_clip_tone(&selection,-1);}
                ui.label(RichText::new(format!("{:+}",app.project.arrangement.clips[index].pitch)).monospace().color(ink()));
                if ui.add_enabled(tone,egui::Button::new(" + ")).on_hover_text("На полтона выше · Shift+↑").clicked() {app.album_clip_tone(&selection,1);}
            });}
            block(ui,"Клип",stacked,|ui| {
                for (label,hint) in [("Дубль","Ctrl+D"),("Удалить","Delete")] {
                    if ui.add_enabled(free,egui::Button::new(label)).on_hover_text(hint).clicked() {
                        app.arr.sel.clear();
                        app.arr.sel.insert(index);
                        app.arr.sel_clip=Some(index);
                        if label=="Дубль" {app.album_clips_duplicate(ctx);} else {app.album_clips_delete(ctx);}
                    }
                }
                if clip.audio && ui.add_enabled(free,egui::Button::new("В MIDI")).on_hover_text("Звук становится MIDI-клипом").clicked() {app.album_clips_to_midi(&selection);}
            });
        };
        if stacked {blocks(ui,self);} else {ui.horizontal_wrapped(|ui|blocks(ui,self));}
        self.project.arrangement.clips.len()!=before
    }

    /// "Опции": only what the header, the clip tools and "Меню" do not have.
    #[cfg(not(any(target_os="android",target_arch="wasm32")))]
    pub(super) fn album_options_content(&mut self,ui:&mut Ui)->bool {
        let mut close=false;
        let size=vec2(ui.available_width(),36.0);
        panel_title(ui,"Дорожки");
        for (mute,label) in [(false,"Enable all tracks"),(true,"Disable all tracks")] {
            if ui.add_sized(size,egui::Button::new(ru(label))).clicked() {
                self.m_playlist_undo_step();
                for track in &mut self.project.arrangement.tracks {track.mute=mute;track.solo=false;}
                self.publish_edits();
                close=true;
            }
        }
        ui.separator();
        panel_title(ui,"Выделенные клипы");
        let selection=self.arr.selection();
        if ui.add_enabled(!selection.is_empty(),egui::Button::new(ru("Render selection")).min_size(size))
            .on_disabled_hover_text("Сначала выдели клипы").clicked() {
            ui.data_mut(|d|d.insert_temp(egui::Id::new("render_selection_job"),selection));
            close=true;
        }
        ui.separator();
        panel_title(ui,"Петля");
        if self.project.loop_on {
            if ui.add_sized(size,egui::Button::new(ru("Export loop · WAV"))).clicked() {
                let (start,end)=self.project.loop_range();
                self.m_export.open=true;
                self.m_start_export_range(false,Some((start,end)));
                close=true;
            }
            if ui.add_sized(size,egui::Button::new(ru("Clear loop"))).clicked() {
                self.project.loop_on=false;
                self.publish_edits();
                close=true;
            }
        } else {
            ui.label(RichText::new("Петля выключена.").color(muted()));
        }
        close
    }

    /// Program update row of "Меню": nothing is downloaded until it is clicked.
    #[cfg(not(any(target_os="android",target_arch="wasm32")))]
    pub(super) fn album_update_label(&self,ctx:&egui::Context)->String {
        use crate::updater::UpState;
        let state=self.updater.get();
        if matches!(state,UpState::Checking|UpState::Downloading|UpState::Done) {
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        match state {
            UpState::Idle=>"Проверить обновления",
            UpState::Checking=>"Проверяю…",
            UpState::Available(_)=>"Есть новая версия · скачать",
            UpState::Latest=>"Новее версии нет",
            UpState::Downloading=>"Скачиваю…",
            UpState::Done=>"Перезапускаю…",
            UpState::Error(_)=>"Не получилось · повторить",
            UpState::NoRepo=>"Адрес обновлений не задан",
        }.to_owned()
    }

    #[cfg(not(any(target_os="android",target_arch="wasm32")))]
    pub(super) fn album_update_click(&self) {
        use crate::updater::UpState;
        let exe=self.live_origin.as_ref().map(|origin|origin.0.clone()).or_else(||std::env::current_exe().ok()).unwrap_or_default();
        match self.updater.get() {
            UpState::Available(_)=>self.updater.download(exe),
            UpState::Checking|UpState::Downloading|UpState::Done=>{}
            _=>self.updater.check(exe),
        }
    }

    /// Export of the song or of one pattern to a WAV file.
    pub(in crate::ui) fn album_export_panel(&mut self,ctx:&egui::Context) {
        use crate::audio_engine::export::{default_bars,BitDepth};
        let mut save=false;
        let mut to_audio=false;
        let close=mobile_side_editor(ctx,egui::Id::new("album_export_settings"),"Экспорт",egui::Align::Min,0.28,|ui| {
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_export_body").auto_shrink([false,true]).show(ui,|ui| {
                ui.spacing_mut().item_spacing=vec2(8.0,8.0);
                let wide=ui.available_width()-12.0;
                let cell=|parts:f32| vec2((wide-8.0*(parts-1.0))/parts,32.0);
                panel_title(ui,"Что сохранить");
                let before=self.export.song;
                ui.horizontal(|ui| {
                    for (song,label,hint) in [(true,"Вся песня","Весь плейлист от начала до конца"),(false,"Паттерн","Только выбранный паттерн по кругу")] {
                        if ui.add_sized(cell(2.0),state_button(label,self.export.song==song)).on_hover_text(hint).clicked() {self.export.song=song;}
                    }
                });
                if before!=self.export.song {
                    let mut project=self.project.clone();
                    project.song_mode=self.export.song;
                    self.export.bars=default_bars(&project);
                }
                panel_title(ui,"Качество");
                ui.label(RichText::new("Частота, Гц").color(muted()));
                ui.horizontal(|ui| {
                    for rate in [44100u32,48000,96000] {
                        if ui.add_sized(cell(3.0),state_button(&rate.to_string(),self.export.rate==rate)).clicked() {self.export.rate=rate;}
                    }
                });
                ui.label(RichText::new("Глубина").color(muted())).on_hover_text("24 бита хватает почти всегда. 32 float: для дальнейшей обработки");
                ui.horizontal(|ui| {
                    for (depth,label) in [(BitDepth::Pcm16,"16 бит"),(BitDepth::Pcm24,"24 бита"),(BitDepth::Float32,"32 float")] {
                        if ui.add_sized(cell(3.0),state_button(label,self.export.depth==depth)).clicked() {self.export.depth=depth;}
                    }
                });
                panel_title(ui,"Длина");
                ui.horizontal(|ui| {
                    ui.add_sized(cell(2.0),egui::DragValue::new(&mut self.export.bars).range(1..=512).prefix("Такты: "));
                    if ui.add_sized(cell(2.0),egui::Button::new("По песне")).on_hover_text("Поставить длину автоматически").clicked() {
                        let mut project=self.project.clone();
                        project.song_mode=self.export.song;
                        self.export.bars=default_bars(&project);
                    }
                });
                ui.add_sized(vec2(wide,32.0),egui::DragValue::new(&mut self.export.tail).range(0.0..=10.0).speed(0.1).fixed_decimals(1).prefix("Хвост: ").suffix(" с"))
                    .on_hover_text("Запас в конце, чтобы эхо и реверб не обрывались");
                ui.separator();
                let tracks=self.project.arrangement.tracks.len();
                self.export.pick.resize(tracks,true);
                check(ui,&mut self.export.only_picked,"Только выбранные дорожки").on_hover_text("Остальные дорожки в файле будут молчать, проект не изменится");
                let mut nothing=false;
                if self.export.only_picked {
                    let audio:Vec<bool>=self.project.arrangement.tracks.iter().map(|track|track.kind==crate::arrangement::TrackKind::Audio).collect();
                    ui.horizontal(|ui| {
                        for (kind,label) in [(0,"Все"),(1,"Ничего"),(2,"MIDI"),(3,"Аудио")] {
                            if ui.add_sized(cell(4.0),egui::Button::new(label)).clicked() {
                                for (pick,audio) in self.export.pick.iter_mut().zip(&audio) {
                                    *pick=match kind {0=>true,1=>false,2=>!*audio,_=>*audio};
                                }
                            }
                        }
                    });
                    for lane in 0..tracks {
                        ui.horizontal(|ui| {
                            let (mark,_)=ui.allocate_exact_size(vec2(4.0,20.0),Sense::hover());
                            ui.painter().rect_filled(mark,2.0,lane_col(lane));
                            check(ui,&mut self.export.pick[lane],self.project.arrangement.tracks[lane].name.as_str());
                        });
                    }
                    nothing=!self.export.pick.iter().any(|pick|*pick);
                    if nothing {ui.colored_label(theme::WARN(),"Ни одна дорожка не выбрана");}
                }
                ui.separator();
                if ui.add_enabled_ui(!nothing,|ui|ui.add_sized(vec2(wide,38.0),state_button("Сохранить WAV…",true))).inner.clicked() {save=true;}
                if self.export.result.starts_with("EXPORT FAILED") {
                    ui.colored_label(RED,lang::ru_message(&self.export.result));
                }
                ui.separator();
                panel_title(ui,"Внутри проекта");
                if ui.add_sized(vec2(wide,38.0),egui::Button::new("Свести микс в аудио")).on_hover_text("Весь плейлист станет одним аудиоклипом в проекте").clicked() {to_audio=true;}
            });
        });
        if close||to_audio {self.export.open=false;self.export.result.clear();}
        if save {self.start_export_file();}
        if to_audio {self.m_render_playlist_mix(ctx);}
    }

    /// F1: the keys that work in this workspace.
    pub(in crate::ui) fn album_help_panel(&mut self,ctx:&egui::Context) {
        const KEYS:&[(&str,&[(&str,&str)])]=&[
            ("Проект",&[("Пробел","играть / пауза"),("Home","в начало"),("Ctrl+S","сохранить"),("Ctrl+Shift+S","сохранить как"),
                ("Ctrl+O","открыть"),("Ctrl+N","новый проект"),("Ctrl+E","экспорт WAV"),("Ctrl+Z","отменить"),("Ctrl+Y","вернуть"),("F10","звук и MIDI")]),
            ("Плейлист",&[("1  2  3","рисовать, резать, рука"),("Ctrl+A","выделить все клипы"),("Ctrl+C  X  V","копировать, вырезать, вставить"),
                ("Ctrl+D","дублировать"),("Ctrl+R","повторить ещё раз"),("Ctrl+K","разрезать у курсора"),("Alt+2 3 4 6 8","разрезать на равные части"),
                ("Ctrl+Q","выровнять по сетке"),("Ctrl+M","выключить клип"),("← →","сдвинуть по сетке"),("Shift+↑ ↓","тон клипа на полтона"),("Ctrl+↑ ↓","тон клипа на октаву"),("Delete","удалить")]),
            ("Дорожки",&[("Ctrl+T","новая MIDI"),("Ctrl+Shift+T","новая аудио"),("Ctrl+Shift+M","новый MIDI-клип")]),
            ("Игра с клавиатуры",&[("Z S X D C V","нижняя октава"),("Q 2 W 3 E R","верхняя октава"),("-  =","октава ниже / выше")]),
        ];
        let close=mobile_side_editor(ctx,egui::Id::new("album_help"),"Клавиши",egui::Align::Min,0.28,|ui| {
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_help_body").auto_shrink([false,true]).show(ui,|ui| {
                ui.spacing_mut().item_spacing.y=6.0;
                for (title,keys) in KEYS {
                    panel_title(ui,title);
                    for (key,action) in *keys {
                        ui.horizontal(|ui| {
                            let (slot,_)=ui.allocate_exact_size(vec2(124.0,24.0),Sense::hover());
                            ui.painter().rect_filled(slot,rr(6.0),card_fill());
                            ui.painter().text(slot.center(),Align2::CENTER_CENTER,*key,FontId::proportional(fs(12.0)),ink());
                            ui.add(egui::Label::new(RichText::new(*action).color(muted())).truncate());
                        });
                    }
                    ui.add_space(6.0);
                }
                ui.label(RichText::new(format!("Winteria DAW {}",env!("CARGO_PKG_VERSION"))).size(fs(12.0)).color(muted()));
            });
        });
        if close {self.show_help=false;}
    }

    /// Look and behaviour of the program: a panel at the right.
    pub(in crate::ui) fn album_settings_panel(&mut self,ctx:&egui::Context) {
        let flag=egui::Id::new("album_settings_open");
        // Ctrl+, opens and closes the settings (as in most programs)
        // by the physical key too: on the Russian layout that key types «б»
        let pressed=ctx.input(|i|i.events.iter().any(|e|matches!(e,egui::Event::Key{key,physical_key,pressed:true,repeat:false,modifiers}
            if modifiers.command && (*key==egui::Key::Comma || *physical_key==Some(egui::Key::Comma)))));
        if pressed {
            let open=ctx.data(|d|d.get_temp::<bool>(flag)).unwrap_or(false);
            ctx.data_mut(|d|d.insert_temp(flag,!open));
        }
        if !ctx.data(|d|d.get_temp::<bool>(flag)).unwrap_or(false) {return;}
        let mut open_audio=false;
        let mut open_keys=false;
        let close=mobile_side_editor(ctx,egui::Id::new("album_settings"),"Настройки",egui::Align::Max,0.30,|ui| {
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_settings_body").auto_shrink([false,true]).show(ui,|ui| {
                ui.spacing_mut().item_spacing=vec2(8.0,8.0);
                let wide=ui.available_width()-12.0;
                let cell=|parts:f32| vec2((wide-8.0*(parts-1.0))/parts,32.0);
                self.album_theme_gallery(ui);
                ui.separator();
                panel_title(ui,"Масштаб");
                ui.horizontal(|ui| {
                    for percent in [80u8,90,100,115,125] {
                        if ui.add_sized(cell(5.0),state_button(&format!("{percent}%"),theme::ui_scale()==percent)).clicked() {
                            theme::set_ui_scale(percent);
                            theme::apply_scale(ui.ctx());
                        }
                    }
                });
                ui.separator();
                // plugins that crashed the program: off until let back
                let banned=crate::plugin_host::blacklist();
                if !banned.is_empty() {
                    panel_title(ui,"Плагины в песочнице");
                    ui.label(RichText::new("Они роняли программу и теперь работают в отдельном процессе: их падение не закроет Winteria. «В программу» — снова запускать внутри").size(fs(11.0)).color(muted()));
                    for (path,why) in banned {
                        let name=std::path::Path::new(&path).file_stem().map(|s|s.to_string_lossy().to_string()).unwrap_or_default();
                        ui.horizontal(|ui| {
                            if ui.add_sized(vec2(78.0,26.0),egui::Button::new("В программу")).on_hover_text(&path).clicked() {
                                crate::plugin_host::blacklist_remove(&path);
                            }
                            ui.add(egui::Label::new(RichText::new(format!("{name} · {why}")).size(fs(12.0))).truncate());
                        });
                    }
                    ui.separator();
                }
                panel_title(ui,"Звук");
                check(ui,&mut self.project.metronome,"Метроном");
                let mut sounds=crate::sounds_on();
                if check(ui,&mut sounds,"Звуки программы").on_hover_text("Заставка, сохранение, экспорт и ошибки. Пока играет проект, они молчат").changed() {
                    crate::set_sounds(sounds);
                    if sounds {crate::chime(crate::Chime::Done);}
                }
                if ui.add_sized(vec2(wide,36.0),egui::Button::new("Звук и MIDI…")).clicked() {open_audio=true;}
                ui.separator();
                panel_title(ui,"Плагины VST");
                {
                    let mut dirs=crate::vst3::extra_dirs();
                    let mut remove=None;
                    for (i,dir) in dirs.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if ui.small_button("×").on_hover_text("Убрать папку").clicked() {remove=Some(i);}
                            ui.add(egui::Label::new(RichText::new(dir).size(12.0)).truncate());
                        });
                    }
                    let mut changed=false;
                    if let Some(i)=remove {dirs.remove(i); changed=true;}
                    if ui.add_sized(vec2(wide,36.0),egui::Button::new("+ Папка с плагинами…")).clicked() {
                        if let Some(folder)=rfd::FileDialog::new().pick_folder() {
                            let text=folder.to_string_lossy().into_owned();
                            if !dirs.contains(&text) {dirs.push(text); changed=true;}
                        }
                    }
                    if changed {crate::vst3::set_extra_dirs(&dirs);}
                    let (searching,files,found,result)=crate::vst2::discover_state();
                    if searching {
                        ui.add_enabled(false,egui::Button::new(format!("Ищу по ПК… DLL проверено {files}, плагинов {found}")).min_size(vec2(wide,36.0)));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    } else if ui.add_sized(vec2(wide,36.0),egui::Button::new("Обнаружить плагины на ПК")).on_hover_text("Ищет VST2 и VST3 на всех дисках и добавляет их папки сюда. Плагины не запускаются, читаются только файлы").clicked() {
                        crate::vst2::discover();
                    }
                    if let Some(text)=result.filter(|_| !searching) {
                        ui.label(RichText::new(text).size(11.0));
                    }
                    let vst2=crate::vst2::cached();
                    ui.label(RichText::new(format!("Найдено VST3: {}, VST2: {}. VST3 ищу в Common Files\\VST3, VST2 в Program Files\\Vstplugins, Steinberg, Common Files\\VST2 и по пути из реестра, плюс в этих папках",crate::vst3::cached().len(),vst2.len())).size(11.0));
                    for (_,name) in crate::vst3::cached().iter() {
                        ui.add(egui::Label::new(RichText::new(format!("VST3 · {name}")).size(11.0)).truncate());
                    }
                    for found in vst2 {
                        let bits=if found.x64 {""} else {" · 32-бит"};
                        ui.add(egui::Label::new(RichText::new(format!("VST2 · {}{bits}",found.name)).size(11.0)).truncate()).on_hover_text(found.path.to_string_lossy());
                    }
                    if ui.small_button("Искать заново").clicked() {crate::vst3::rescan(); crate::vst2::rescan();}
                }
                ui.separator();
                panel_title(ui,"Помощь");
                if ui.add_sized(vec2(wide,36.0),egui::Button::new("Клавиши · F1")).clicked() {open_keys=true;}
            });
        });
        if close||open_audio||open_keys {
            ctx.data_mut(|d|d.remove::<bool>(flag));
            ctx.animate_bool(egui::Id::new("album_settings").with("animation"),false);
        }
        if open_audio {self.show_audio=true;}
        if open_keys {self.show_help=true;}
    }

    /// Output device, buffer, MIDI input and the master Punch: a panel on the left.
    pub(in crate::ui) fn album_audio_panel(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new("album_audio_settings");
        let close=mobile_side_editor(ctx,id,"Звук и MIDI",egui::Align::Min,0.28,|ui| {
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_audio_settings_body").auto_shrink([false,true]).show(ui,|ui| {
                ui.spacing_mut().item_spacing.y=8.0;
                let wide=ui.available_width()-12.0;
                let half=(wide-8.0)/2.0;
                let mut reopen=false;
                let mut sounds=crate::sounds_on();
                if check(ui,&mut sounds,"Звуки программы").on_hover_text("Заставка, сохранение, экспорт и ошибки. Пока играет проект, они молчат").changed() {
                    crate::set_sounds(sounds);
                    if sounds {crate::chime(crate::Chime::Done);}
                }
                panel_title(ui,"Выход звука");
                egui::ComboBox::from_id_salt("album_audio_device").width(wide).truncate().selected_text(self.dev_sel.clone()).show_ui(ui,|ui| {
                    for name in self.audio.devices.clone() {
                        reopen|=ui.selectable_value(&mut self.dev_sel,name.clone(),name).clicked();
                    }
                });
                if ui.button("Найти устройства заново").clicked() {self.audio.refresh_devices();}
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("Частота").color(muted()));
                        egui::ComboBox::from_id_salt("album_audio_rate").width(half-8.0).selected_text(format!("{} Гц",self.rate_sel)).show_ui(ui,|ui| {
                            for rate in self.audio.rates.clone() {
                                reopen|=ui.selectable_value(&mut self.rate_sel,rate,format!("{rate} Гц")).clicked();
                            }
                        });
                    });
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        ui.label(RichText::new("Буфер").color(muted())).on_hover_text("Меньше: быстрее отклик. Больше: меньше треска");
                        let rate=self.audio.sample_rate.max(1) as f32;
                        let label=|frames:u32| if frames==0 {"Авто".to_owned()} else {format!("{frames} · {:.0} мс",frames as f32/rate*1000.0)};
                        egui::ComboBox::from_id_salt("album_audio_buffer").width(half-8.0).selected_text(label(self.buffer_sel)).show_ui(ui,|ui| {
                            for frames in [0u32,64,128,256,512,1024,2048] {
                                reopen|=ui.selectable_value(&mut self.buffer_sel,frames,label(frames)).clicked();
                            }
                        });
                    });
                });
                if reopen {
                    self.audio.open_pinned(&self.dev_sel,self.rate_sel,self.buffer_sel);
                    self.rate_sel=self.audio.sample_rate;
                    // kept for next time, and for this device when it is picked again
                    let mut prefs=crate::ui::device_prefs::DevicePrefs::load();
                    prefs.pinned=self.audio.pinned.clone();
                    if self.audio.error.is_none() {prefs.remember(&self.dev_sel,self.audio.sample_rate,self.buffer_sel);}
                    prefs.save();
                }
                match &self.audio.error {
                    Some(error)=>{ui.colored_label(RED,error);}
                    None=>{ui.label(RichText::new(format!("Работает · {} Гц",self.audio.sample_rate)).color(theme::GOOD()));}
                }
                ui.separator();
                self.album_listening(ui,wide);
                ui.separator();
                panel_title(ui,"MIDI-клавиатура");
                let selected=self.midi.selected.clone();
                egui::ComboBox::from_id_salt("album_midi_input").width(wide).truncate().selected_text(selected.clone().unwrap_or_else(||"Не выбрана".into())).show_ui(ui,|ui| {
                    if ui.selectable_label(selected.is_none(),"Не выбрана").clicked() {self.midi.disconnect();}
                    for port in self.midi.ports.clone() {
                        if ui.selectable_label(selected.as_deref()==Some(port.as_str()),&port).clicked() {self.midi.connect(&port);}
                    }
                });
                if ui.button("Найти MIDI заново").clicked() {self.midi.refresh();}
                if let Some(error)=&self.midi.error {ui.colored_label(RED,error);}
                if self.midi.ports.is_empty() {
                    ui.label(RichText::new("MIDI-устройств нет. Играть можно и на обычной клавиатуре, как в FL: нижняя октава Z S X D C V, верхняя Q 2 W 3 E, клавиши - и = меняют октаву.").color(muted()));
                }
                ui.separator();
                panel_title(ui,"Punch");
                ui.label(RichText::new("Плотный низ: 808 слышно и в маленьких динамиках. Сохраняется в проекте и в экспорте.").color(muted()));
                ui.horizontal(|ui| {
                    let size=vec2((wide-16.0)/3.0,32.0);
                    for (amount,label) in [(0.0f32,"Выкл"),(0.6,"Вкл"),(1.0,"Максимум")] {
                        let on=(self.project.punch-amount).abs()<0.05;
                        if ui.add_sized(size,state_button(label,on)).clicked() && !on {
                            self.m_playlist_undo_step();
                            self.project.punch=amount;
                        }
                    }
                });
            });
        });
        if close {
            self.show_audio=false;
            ctx.animate_bool(id.with("animation"),false);
        }
    }

    pub(super) fn album_instrument_window(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(devices_ui::INSTRUMENT_EDITOR);
        let Some(lane)=ctx.data(|d|d.get_temp::<usize>(id)) else{ctx.data_mut(|d|d.remove::<usize>(id.with("opened_for")));return;};
        let Some(track)=self.project.arrangement.tracks.get(lane).and_then(|t|t.instrument)else{ctx.data_mut(|d|d.remove::<usize>(id));return;};
        self.inst=instruments_ui::Inst::from_track(track);
        let mut open=!esc_layer(ctx,id);let mut picked=None;
        // "Сакура · Сакура" says one thing twice: a track named after its instrument shows the name once
        let lane_name=&self.project.arrangement.tracks[lane].name;
        let title=if lane_name==track.name() {lane_name.clone()} else {format!("{lane_name} · {}",track.name())};
        // each opening puts the window in the middle of the screen, and it never leaves the screen: a window that had
        // wandered off (or was left behind other layers) looked like a Редактор button that does nothing
        let screen=ctx.screen_rect();
        let opened_for=id.with("opened_for");
        let fresh=ctx.data(|d|d.get_temp::<usize>(opened_for))!=Some(lane);
        ctx.data_mut(|d|d.insert_temp(opened_for,lane));
        let mut window=egui::Window::new(title)
            .id(id.with("desktop_modal")).order(egui::Order::Foreground).open(&mut open).default_size(vec2(720.0,500.0)).min_width(400.0)
            .max_height(screen.height()-40.0).constrain_to(screen.shrink(8.0))
            .movable(true).resizable(true).collapsible(false);
        if fresh {
            window=window.current_pos(screen.center()-vec2(360.0,250.0).min(screen.size()*0.5-vec2(8.0,8.0)));
            ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground,id.with("desktop_modal")));
        }
        window.show(ctx,|ui| {
                mobile_visuals(ui);
                picked=instruments_ui::show_mobile(ui,&mut self.project,&mut self.inst,lane);
            });
        if let Some(track)=picked {self.project.arrangement.tracks[lane].instrument=Some(track);self.roll.track=track;self.live_track=track;}
        if !open{ctx.data_mut(|d|{d.remove::<usize>(id);d.remove::<usize>(opened_for);});}
    }

    /// One editor for a clip (audio or MIDI) or for its track: the right sidebar, in the Patterns' place.
    /// False when it is closed and the Patterns belong there.
    fn album_editor_sidebar(&mut self,ctx:&egui::Context)->bool {
        let track_id=egui::Id::new("m_track_sheet_open");
        let clip_id=egui::Id::new("m_clip_sheet_selection");
        let id=egui::Id::new("album_editor");
        let track_open=ctx.data(|d|d.get_temp::<bool>(track_id)).unwrap_or(false);
        let audio=|app:&Self,index:usize|app.project.arrangement.clips.get(index).is_some_and(|clip|clip.audio);
        let opened=ctx.data(|d|d.get_temp::<usize>(clip_id))
            .filter(|&index|!track_open && self.arr.sel_clip==Some(index) && audio(self,index));
        let midi_id=egui::Id::new(MIDI_CLIP_SIDEBAR);
        let midi=ctx.data(|d|d.get_temp::<usize>(midi_id)).filter(|&index|!track_open && opened.is_none()
            && self.arr.sel_clip==Some(index) && self.project.arrangement.clips.get(index).is_some_and(|clip|!clip.audio));
        if midi.is_none() {ctx.data_mut(|d|d.remove::<usize>(midi_id));}
        if !track_open && opened.is_none() && midi.is_none() {ctx.data_mut(|d|d.remove::<(bool,Option<usize>)>(id));return false;}
        if let Some(index)=midi {self.arr.sel_lane=self.project.arrangement.clips[index].lane;}
        if let Some(index)=opened {self.arr.sel_lane=self.project.arrangement.clips[index].lane;}
        let lane=self.arr.sel_lane;
        let Some(track)=self.project.arrangement.tracks.get(lane)else{return false;};
        // no Клип / Дорожка switch: the sidebar is the editor of what was opened — the audio clip itself, or the track
        let clip=opened;
        let title=match (clip.and_then(|index|self.project.audio_pool.get(self.project.arrangement.clips[index].pattern)),
            midi.and_then(|index|self.project.patterns.get(self.project.arrangement.clips[index].pattern))) {
            (Some(sample),_)=>format!("Клип · {}",sample.name),
            (None,Some(pattern))=>format!("Клип · {}",pattern.name),
            _=>format!("Дорожка · {}",track.name),
        };
        let tab=if clip.is_some() {0} else {1};
        let width=(ctx.screen_rect().width()*0.23).clamp(360.0,440.0);
        let mut close=esc_layer(ctx,id);
        let mut deleted=false;
        egui::SidePanel::right("album_editor_docked").exact_width(width).resizable(false)
            .frame(Frame::none().fill(bar_fill()).inner_margin(10.0)).show(ctx,|ui|{
                mobile_visuals(ui);
                // the title line is as high as the top bar beside it
                let top=ui.cursor().top();
                ui.allocate_ui_with_layout(vec2(ui.available_width(),30.0),egui::Layout::left_to_right(egui::Align::Center),|ui|{
                    close|=sheet_title(ui,&title,16.0);
                });
                ui.painter().hline(ui.clip_rect().x_range(),top+39.5,Stroke::new(1.0,surface_edge()));
                ui.add_space(12.0);
                let body=ui.available_height().max(80.0);
                match clip.filter(|_|tab==0) {
                    Some(index)=>self.album_clip_page(ui,index,body),
                    None if midi.is_some()=>self.album_midi_clip_page(ui,midi.unwrap_or_default()),
                    None=>{
                        if self.album_track_actions(ui){deleted=true;return;}
                        self.album_quick_rhythm(ui);
                        ui.separator();
                        let body=ui.available_height().max(80.0);
                        // Track Settings owns its scrolling panes and needs a finite viewport.
                        ui.allocate_ui_with_layout(vec2(ui.available_width(),body),egui::Layout::top_down(egui::Align::Min),|ui|{
                            let mut detail=arrangement_ui::DetailCtx{roll_track:&mut self.roll.track,live_track:&mut self.live_track,inst:&mut self.inst};
                            devices_ui::mobile_track_settings(ui,&mut self.project,&mut self.arr,&mut detail,&mut self.plugin_window,&mut self.lib,&self.shared);
                        });
                    }
                }
            });
        if close || deleted {
            ctx.data_mut(|d|{d.insert_temp(track_id,false);d.remove::<usize>(clip_id);d.remove::<usize>(midi_id);});
            ctx.request_repaint();
        }
        // the pickers belong to the editor however it was opened, from the clip or from the track
        let picker=egui::Id::new(devices_ui::EFFECT_PICKER);
        let presets=egui::Id::new(devices_ui::EFFECT_PRESETS);
        if let Some(target)=ctx.data(|d|d.get_temp::<devices_ui::EffectPresetTarget>(presets)){
            self.m_track_effect_presets(ctx,presets,target);
        }else if ctx.data(|d|d.get_temp::<usize>(picker))==Some(self.arr.sel_lane){
            self.m_track_effect_picker(ctx,picker,self.arr.sel_lane);
        }else{self.m_instrument_panel(ctx);}
        true
    }

    /// FL's "fill each N steps" for a whole track: a MIDI track gets notes, an audio track copies of its sound,
    /// every 1/16, 1/8, 1/4, 1/2 or bar, on the offbeats or at random.
    fn album_quick_rhythm(&mut self,ui:&mut Ui) {
        let lane=self.arr.sel_lane;
        let Some(track)=self.project.arrangement.tracks.get(lane) else {return;};
        if track.playlist_locked {return;}
        let audio=track.kind==crate::arrangement::TrackKind::Audio;
        let id=egui::Id::new("album_quick_rhythm");
        let mut bars=ui.data(|d|d.get_temp::<u32>(id.with("bars"))).unwrap_or(4);
        let mut pick:Option<(u32,u8)>=None; // (step in ticks, 0 on the grid / 1 offbeats / 2 random / 3 clear)
        egui::CollapsingHeader::new(RichText::new("Быстрый ритм").strong()).id_salt(id).default_open(false).show(ui,|ui| {
            ui.label(RichText::new(if audio {"Расставит копии звука дорожки по сетке, начиная с её клипа"} else {"Заполнит ноты дорожки по сетке: та же высота, что у её нот"}).size(fs(10.5)).color(muted()));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Тактов").color(muted()));
                for n in [1u32,2,4,8] {
                    if ui.add(state_button(&n.to_string(),bars==n).min_size(vec2(30.0,24.0))).clicked() {bars=n;}
                }
            });
            let beat=TICKS_PER_BAR/4;
            ui.horizontal_wrapped(|ui| {
                for (label,step) in [("1/16",beat/4),("1/8",beat/2),("1/4",beat),("1/2",beat*2),("Такт",TICKS_PER_BAR)] {
                    if ui.add(egui::Button::new(label).min_size(vec2(44.0,26.0))).on_hover_text(format!("Каждые {label}")).clicked() {pick=Some((step,0));}
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Офбиты").on_hover_text("Между долями: хэт, бас в отскок").clicked() {pick=Some((beat,1));}
                if ui.button("Случайно").on_hover_text("Восьмые, примерно половина из них").clicked() {pick=Some((beat/2,2));}
                if ui.button("Очистить").clicked() {pick=Some((beat,3));}
            });
        });
        ui.data_mut(|d|d.insert_temp(id.with("bars"),bars));
        let Some((step,mode))=pick else {return;};
        let span=bars*TICKS_PER_BAR;
        // the same choice gives the same "random" each time: seeded by the track and the length
        let mut seed=(lane as u32+1).wrapping_mul(2654435761)^span;
        let mut keep=|at:u32| match mode {
            2=>{seed^=seed<<13;seed^=seed>>17;seed^=seed<<5;at==0 || seed%2==0}
            _=>true,
        };
        let starts:Vec<u32>=if mode==3 {Vec::new()} else {
            let first=if mode==1 {step/2} else {0};
            (0..).map(|k|first+k*step).take_while(|&at|at<span).filter(|&at|keep(at)).collect()
        };
        self.m_playlist_undo_step();
        if audio {
            let Some(source)=self.arr.sel_clip.filter(|&i|self.project.arrangement.clips.get(i).is_some_and(|c|c.audio && c.lane==lane))
                .or_else(||self.project.arrangement.clips.iter().position(|c|c.audio && c.lane==lane)) else {
                self.status="Сначала положи звук на эту дорожку".into();
                return;
            };
            let clip=self.project.arrangement.clips[source];
            let from=clip.start;
            // the copies of this sound in the span are replaced; other sounds on the track stay
            self.project.arrangement.clips.retain(|c|!(c.audio && c.lane==lane && c.pattern==clip.pattern && c.start>=from && c.start<from+span));
            let len=clip.len.min(step).max(1);
            for at in &starts {
                self.project.arrangement.clips.push(crate::arrangement::Clip{start:from+at,len,..clip});
            }
            self.arr.sel_clip=None;
            self.arr.sel.clear();
            self.status=if starts.is_empty() {"Копии звука убраны".into()} else {format!("Звук расставлен: {} раз за {} такт.",starts.len(),bars)};
        } else {
            let pi=self.project.lane_pattern(lane);
            // the note most used on this track, else middle C
            let pattern=&self.project.patterns[pi];
            let mut counts=[0u32;128];
            for note in &pattern.notes {counts[note.pitch as usize & 127]+=1;}
            let pitch=(0..128).max_by_key(|&p|counts[p]).filter(|&p|counts[p]>0).unwrap_or(60) as u8;
            let instrument=self.project.arrangement.tracks[lane].instrument.unwrap_or(self.roll.track);
            let pattern=&mut self.project.patterns[pi];
            pattern.notes.retain(|note|!(note.pitch==pitch && note.start<span));
            let len=(step*3/4).max(TICKS_PER_STEP/2);
            for &at in &starts {
                pattern.notes.push(crate::piano_roll::Note{start:at,len,pitch,vel:100,track:instrument,slide:false,mute:false,pan:0,chance:100});
            }
            pattern.notes.sort_by_key(|note|note.start);
            let steps_needed=span.div_ceil(TICKS_PER_STEP);
            if pattern.length_steps<steps_needed {pattern.length_steps=steps_needed;}
            // the track's clip in the Playlist shows the whole span
            if let Some(clip)=self.project.arrangement.clips.iter_mut().find(|c|c.lane==lane && !c.audio && c.pattern==pi) {
                if clip.len<span {clip.len=span;}
            } else if !starts.is_empty() {
                let at=self.project.arrangement.clips.iter().filter(|c|c.lane==lane).map(|c|c.start).min().unwrap_or(0);
                let clip=crate::arrangement::Clip::new(pi,lane,at,span,false);
                self.project.arrangement.clips.push(clip);
            }
            self.status=if starts.is_empty() {"Ноты ритма убраны".into()} else {format!("Ритм заполнен: {} нот за {} такт.",starts.len(),bars)};
        }
        self.publish_edits();
    }

    /// Mute, solo, lock and delete of the selected track, above its settings. Returns true when the track was deleted.
    fn album_track_actions(&mut self,ui:&mut Ui)->bool {
        let lane=self.arr.sel_lane;
        let Some(track)=self.project.arrangement.tracks.get(lane) else {return true;};
        let (muted_track,solo,locked,grouped)=(track.mute,track.solo,track.playlist_locked,track.group!=0);
        let can_delete=!locked && self.project.arrangement.tracks.len()>1;
        let confirm_id=egui::Id::new("album_track_delete_confirm");
        let confirm=can_delete && ui.data(|d|d.get_temp::<usize>(confirm_id))==Some(lane);
        ui.spacing_mut().item_spacing=vec2(8.0,8.0);
        let size=vec2(((ui.available_width()-8.0)/2.0).max(1.0),32.0);
        let (mut delete,mut mute,mut soloed,mut lock,mut ungroup)=(false,false,false,false,false);
        if confirm {
            ui.label(ru("Delete this track and its clips?"));
            ui.horizontal(|ui| {
                delete=ui.add_sized(size,egui::Button::new(RichText::new("Удалить").color(RED))).clicked();
                if ui.add_sized(size,egui::Button::new(ru("Cancel"))).clicked() {ui.data_mut(|d|d.remove::<usize>(confirm_id));}
            });
        } else {
            // mute and solo are the M and S buttons on the track card: not repeated here
            ui.horizontal(|ui| {
                lock=ui.add_sized(size,state_button(if locked {"Заблокирована"} else {"Заблокировать"},locked))
                    .on_hover_text(ru(if locked {"Unlock track"} else {"Lock track"})).clicked();
                ui.add_enabled_ui(can_delete,|ui| {
                    if ui.add_sized(size,egui::Button::new("Удалить…")).on_hover_text(ru("Delete track…")).clicked() {
                        ui.data_mut(|d|d.insert_temp(confirm_id,lane));
                    }
                });
            });
            if grouped && !locked {ungroup=ui.add_sized(vec2(ui.available_width(),32.0),egui::Button::new(ru("Remove from group"))).clicked();}
        }
        if mute || soloed || lock || ungroup {
            self.m_playlist_undo_step();
            let track=&mut self.project.arrangement.tracks[lane];
            track.mute^=mute;track.solo^=soloed;track.playlist_locked^=lock;
            if lock {self.arr.sel_clip=None;self.arr.sel.clear();}
            if ungroup {self.project.arrangement.ungroup_playlist_track(lane);}
        }
        if delete {
            self.m_playlist_undo_step();
            self.project.arrangement.remove_track(lane);
            self.project.session.remove_lane(lane);
            self.arr.sel_lane=lane.min(self.project.arrangement.tracks.len()-1);
            self.arr.sel_clip=None;self.arr.sel.clear();
            ui.data_mut(|d| {d.remove::<usize>(confirm_id);d.remove::<usize>(egui::Id::new("m_clip_sheet_selection"));});
        }
        delete
    }

    /// The sidebar of a MIDI clip: its tools, its name, making it unique, its transpose, and its notes.
    fn album_midi_clip_page(&mut self,ui:&mut Ui,index:usize) {
        if self.album_clip_blocks(ui,&ui.ctx().clone(),index,true) {return;}
        ui.add_space(6.0);
        let Some(clip)=self.project.arrangement.clips.get(index).copied()else{return;};
        let ctx=ui.ctx().clone();
        let project=&mut self.project;
        let state=&mut self.arr;
        devices_ui::track_settings_section(ui,"Клип",|ui|{
            let name=project.patterns.get(clip.pattern).map_or(String::new(),|pattern|pattern.name.clone());
            let notes=project.patterns.get(clip.pattern).map_or(0,|pattern|pattern.notes.len());
            ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
            ui.label(RichText::new(format!("Нот: {notes} · тактов: {:.2}",clip.len as f32/TICKS_PER_BAR as f32)).color(muted()));
            devices_ui::unique_button(ui,project,state,index);
        });
        devices_ui::track_settings_section(ui,"Звучание",|ui|{
            if let Some(clip)=project.arrangement.clips.get_mut(index) {devices_ui::pitch_row(ui,"Транспозиция клипа",&mut clip.pitch);}
        });
        if ui.add_sized([ui.available_width(),32.0],egui::Button::new("Открыть ноты")).clicked() {self.m_open_playlist_clip(&ctx,index);}
    }

    fn album_clip_page(&mut self,ui:&mut Ui,index:usize,height:f32) {
        let Some(clip)=self.project.arrangement.clips.get(index).copied()else{return;};
        let id=egui::Id::new("album_audio_context");
        // the length on the slider is forgotten when the clip gets another length elsewhere
        let length_id=id.with("length");
        let mut bars=ui.data(|d|d.get_temp::<(usize,u32,f32)>(length_id)).filter(|old|old.0==index && old.1==clip.len)
            .map_or(clip.len as f32/TICKS_PER_BAR as f32,|old|old.2);
        let side_w=74.0;
        let mut stretch=false;
        ui.horizontal_top(|ui| {
            let main_w=(ui.available_width()-side_w-10.0).max(120.0);
            ui.allocate_ui_with_layout(vec2(main_w,height),egui::Layout::top_down(egui::Align::Min),|ui| {
                ui.set_width(main_w);
                mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_audio_controls").auto_shrink([false,true])
                    .max_height(height).show(ui,|ui| {
                    if self.album_clip_blocks(ui,&ui.ctx().clone(),index,true) {return;}
                    ui.add_space(6.0);
                    let Some(clip)=self.project.arrangement.clips.get(index).copied()else{return;};
                    let playhead=Some(self.playhead_tick(ui.ctx()));
                    let clips=self.project.arrangement.clips.len();
                    stretch=devices_ui::album_audio_clip(ui,&mut self.project,&mut self.arr,&mut self.lib,&self.shared,index,&mut bars,playhead);
                    // chopping the clip into pieces is its own step of the history
                    if self.project.arrangement.clips.len()>clips+1 { self.m_playlist_undo_step(); }
                    let _=clip;
                });
            });
            // the knobs: a mini sidebar of their own
            let (line,_)=ui.allocate_exact_size(vec2(1.0,height.min(420.0)),Sense::hover());
            ui.painter().vline(line.center().x,line.y_range(),Stroke::new(1.0,surface_edge()));
            ui.allocate_ui_with_layout(vec2(side_w,height),egui::Layout::top_down(egui::Align::Center),|ui| {
                devices_ui::album_clip_side(ui,&mut self.project,index,&mut bars);
            });
        });
        ui.data_mut(|d|d.insert_temp(length_id,(index,clip.len,bars)));
        if stretch {
            self.m_playlist_undo_step();
            match self.project.stretch_clip(index,(bars*TICKS_PER_BAR as f32).round().max(1.0)as u32){
                Ok(())=>self.status="Звук растянут, высота прежняя. Файл не изменён".into(),
                Err(error)=>self.status=error,
            }
        }
    }

    /// The mixer (left), the Piano Roll (right) and the Drum Rack are too wide to be open together: the one opened last replaces the others.
    fn album_one_left_panel(&mut self,ctx:&egui::Context) {
        let (mixer_id,drum_id,seen)=(egui::Id::new(MIXER_SHEET),egui::Id::new(DRUM_OPEN),egui::Id::new("album_left_panels_seen"));
        let flag=|id|ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
        let now=[flag(mixer_id),self.m_sec==SEC_PIANO || self.m_clip_piano_open(ctx),flag(drum_id)];
        let before=ctx.data(|d|d.get_temp::<[bool;3]>(seen)).unwrap_or_default();
        let mut left=now;
        if now[0] && !before[0] {
            if now[1] {
                self.roll.stop_preview(&self.shared);
                roll_ui::give_focus_to_roll(ctx,false);
                if self.m_sec==SEC_PIANO {
                    self.m_sec=SEC_PLAYLIST;
                    ctx.animate_bool(egui::Id::new("album_main_piano_animation"),false);
                }
                ctx.data_mut(|d|d.remove::<usize>(egui::Id::new("m_clip_sheet_selection")));
            }
            ctx.data_mut(|d|d.insert_temp(drum_id,false));
            left=[true,false,false];
        } else if now[0] && ((now[1] && !before[1]) || (now[2] && !before[2])) {
            ctx.data_mut(|d|d.insert_temp(mixer_id,false));
            left[0]=false;
        }
        ctx.data_mut(|d|d.insert_temp(seen,left));
    }

    /// The mixer, laid out the classic way: a panel along the bottom over the whole window, the channels in a row
    /// from the left and the effect slots of the chosen one in a column on the right.
    #[allow(dead_code)] // the strip mixer, replaced by the node graph (mixer_nodes.rs)
    fn album_mixer_sheet(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(MIXER_SHEET);
        let open=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
        let t=slide_progress(ctx,id.with("album_animation"),open,0.12);
        if t<=0.0{return;}
        let screen=ctx.screen_rect();
        let floor=ctx.data(|d|d.get_temp::<f32>(egui::Id::new("album_work_bottom"))).unwrap_or(screen.bottom());
        // tall enough for the faders, and the top of the Playlist stays in sight
        let height=((floor-screen.top())*0.62).max(440.0).min(floor-screen.top()-50.0);
        let size=vec2(screen.width(),height);
        let mut close=open && esc_layer(ctx,id);
        let mut selected=ctx.data(|d|d.get_temp::<usize>(egui::Id::new(MIX_CHANNEL))).unwrap_or(crate::mixer::NUM_STRIPS);
        self.project.insert_fx.resize_with(NUM_INSERTS,Vec::new);
        egui::Area::new(id.with("album_sheet")).order(egui::Order::Foreground).constrain(false).movable(false)
            .fixed_pos(pos2(screen.left(),floor-height*t)).show(ctx,|ui| {
            // sliding in, it comes out from behind the player
            let shown=Rect::from_min_max(screen.min,pos2(screen.right(),floor));
            ui.set_clip_rect(shown);
            let (rect,_)=ui.allocate_exact_size(size,Sense::click());
            ui.painter().rect_filled(rect,0.0,p_bg());
            ui.painter().line_segment([rect.left_top(),rect.right_top()],Stroke::new(1.0,outline()));
            let inner=rect.shrink2(vec2(10.0,8.0));
            let head=Rect::from_min_size(inner.min,vec2(inner.width(),34.0));
            let body=Rect::from_min_max(pos2(inner.left(),head.bottom()+8.0),inner.max);
            let slots_w=(body.width()*0.17).clamp(260.0,340.0);
            let effects=Rect::from_min_max(pos2(body.right()-slots_w,body.top()),body.max);
            let channels=Rect::from_min_max(body.min,pos2(effects.left()-10.0,body.bottom()));
            let mut part=|ui:&mut Ui,salt:&str,area:Rect,layout:egui::Layout| {
                let mut child=ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(area).layout(layout));
                child.set_clip_rect(area.expand(2.0).intersect(shown));
                mobile_visuals(&mut child);
                child
            };
            let mut top=part(ui,"mixer_head",head,egui::Layout::left_to_right(egui::Align::Center));
            panel_title(&mut top,ru("Mixer Sheet"));
            top.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {close|=close_button(ui);});

            let mut strips=part(ui,"mixer_channels",channels,egui::Layout::left_to_right(egui::Align::Min));
            if self.album_mixer_card(&mut strips,crate::mixer::NUM_STRIPS,selected,channels.height()-18.0){selected=crate::mixer::NUM_STRIPS;}
            strips.spacing_mut().scroll=egui::style::ScrollStyle::solid();
            strips.spacing_mut().scroll.bar_width=8.0;
            egui::ScrollArea::horizontal().scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .id_salt("album_mixer_channels").auto_shrink([false,false]).show(&mut strips,|ui| {
                ui.horizontal_top(|ui| {for channel in 0..crate::mixer::NUM_STRIPS {
                    if self.album_mixer_card(ui,channel,selected,channels.height()-18.0){selected=channel;}
                }});
            });

            ui.painter().rect_filled(effects,rr(10.0),card_fill());
            ui.painter().rect_stroke(effects,rr(10.0),Stroke::new(1.0,surface_edge()));
            let mut chain=part(ui,"mixer_effects",effects.shrink(10.0),egui::Layout::top_down(egui::Align::Min));
            let insert=if selected>=NUM_CH && selected<crate::mixer::NUM_STRIPS {Some(selected-NUM_CH)}
                else if selected<NUM_CH {self.project.channels[selected].output} else {None};
            // a channel that goes straight to the master still shows slots of its own: a free insert, which becomes
            // the channel's with its first effect
            let waiting=if selected<NUM_CH && insert.is_none() {super::devices_ui::free_insert(&self.project)} else {None};
            chain.label(RichText::new(ru("FX CHAIN")).strong().color(p_accent()));
            let title=if waiting.is_some() {format!("Эффекты канала {}",self.project.channels[selected].name)}
                else {insert.map_or_else(||ru("Master effects").to_owned(),|insert|format!("Эффекты инсерта {}",insert+1))};
            chain.label(RichText::new(title).color(muted()));
            chain.horizontal(|ui| {
                if selected<NUM_CH {
                    ui.label(format!("{}  ›",self.project.channels[selected].name));
                    egui::ComboBox::from_id_salt("album_fx_bus").selected_text(self.project.channels[selected].output.map_or_else(||"Мастер".to_owned(),|insert|format!("Инсерт {}",insert+1))).show_ui(ui,|ui| {
                        ui.selectable_value(&mut self.project.channels[selected].output,None,"Мастер");
                        for insert in 0..NUM_INSERTS{ui.selectable_value(&mut self.project.channels[selected].output,Some(insert),format!("Инсерт {}",insert+1));}
                    });
                }
            });
            chain.add_space(6.0);
            let channel=insert.or(waiting).map_or(MobileMixerChannel::Master,MobileMixerChannel::Insert);
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_fx_scroll").auto_shrink([false,false]).show(&mut chain,|ui| {self.m_mixer_slots(ui,channel);});
            if let Some(own)=waiting.filter(|&own|self.project.insert_fx.get(own).is_some_and(|chain|chain.iter().any(|slot|!slot.empty))) {
                self.project.channels[selected].output=Some(own);
                self.publish_edits();
            }
        });
        ctx.data_mut(|d| {d.insert_temp(egui::Id::new(MIX_CHANNEL),selected);if close{d.insert_temp(id,false);}});
    }

    fn album_mixer_card(&mut self,ui:&mut Ui,index:usize,selected:usize,height:f32)->bool {
        let master=index==crate::mixer::NUM_STRIPS;
        let width=112.0;
        let mut tapped=false;
        Frame::none().fill(card_fill()).rounding(rr(10.0)).stroke(Stroke::new(if index==selected{1.5}else{1.0},if index==selected{p_accent()}else{surface_edge()}))
            .inner_margin(7.0).show(ui,|ui| {
                // Frames inherit the horizontal strip layout; each channel's controls stack vertically.
                ui.vertical(|ui| {
                ui.set_width(width-14.0);ui.set_min_height(height-14.0);
                ui.spacing_mut().slider_width=width-14.0;
                ui.spacing_mut().interact_size=vec2(24.0,24.0);
                ui.spacing_mut().button_padding=vec2(5.0,3.0);
                ui.spacing_mut().item_spacing.x=4.0;
                let number=if master{"M".to_owned()}else{(index+1).to_string()};
                ui.add_sized([width-14.0,12.0],egui::Label::new(RichText::new(number).size(fs(10.0)).color(muted())));
                let name=if master{"Мастер".to_owned()}else{self.project.channels[index].name.clone()};
                if ui.add_sized([width-14.0,26.0],egui::Button::new(RichText::new(name).size(fs(11.0)).color(if master{on_accent()}else{ink()})).fill(if master{p_accent()}else{lane_col(index).gamma_multiply(0.6)})).clicked(){tapped=true;}
                let color=if master{p_accent()}else{lane_col(index)};
                if !master {rail_slider(ui,&mut self.project.channels[index].pan,-1.0,1.0,vec2(width-14.0,22.0),color,true).on_hover_text(ru("Pan"));}
                else {ui.add_sized([width-14.0,22.0],egui::Label::new(RichText::new(ru("Output")).size(fs(11.0)).color(muted())));}
                let peak=self.shared.peak(index);
                ui.horizontal(|ui| {
                    let value=if master{&mut self.project.master_volume}else{&mut self.project.channels[index].volume};
                    rail_slider(ui,value,0.0,1.5,vec2(34.0,(height-151.0).max(75.0)),color,false);
                    album_vertical_meter(ui,peak,(height-151.0).max(75.0));
                });
                let value=if master{self.project.master_volume}else{self.project.channels[index].volume};
                ui.label(RichText::new(format!("{:+.1} dB",widgets::db(value))).size(fs(10.0)));
                if !master {ui.horizontal(|ui| {
                    let ch=&mut self.project.channels[index];
                    if toggle(ui,"M",ch.mute,RED).on_hover_text("Выключить канал").clicked(){ch.mute=!ch.mute;}
                    if toggle(ui,"S",ch.solo,AMBER).on_hover_text("Соло").clicked(){ch.solo=!ch.solo;}
                    if toggle(ui,"FX",false,p_accent()).on_hover_text("Эффекты канала").clicked(){tapped=true;}
                });}
                });
            });
        tapped
    }
}

/// The same cross closes every panel of the workspace.
pub(super) fn close_button(ui:&mut Ui)->bool {
    ui.add(egui::Button::new(RichText::new("×").size(fs(16.0))).min_size(vec2(32.0,30.0))).on_hover_text("Закрыть · Esc").clicked()
}

/// One cell of the right column: an icon with its name; the whole cell is the button.
fn column_tool(ui:&mut Ui,symbol:Icon,caption:&str,hint:&str,active:bool,enabled:bool)->bool {
    let text=ui.painter().layout_no_wrap(caption.to_owned(),FontId::proportional(fs(12.0)),ink()).size().x;
    let (rect,hit)=ui.allocate_exact_size(vec2(text+46.0,32.0),if enabled {Sense::click()} else {Sense::hover()});
    let on=ui.ctx().animate_bool_with_time(hit.id.with("on"),active,0.12);
    let p=ui.painter();
    p.rect_filled(rect,rr(9.0),card_fill());
    if on>0.0 {
        p.rect_filled(rect,rr(9.0),selected_fill().gamma_multiply(on));
    }
    if enabled {control_state(p,rect,rr(9.0),&hit,ink());}
    let dim=if enabled {1.0} else {0.45};
    icon(p,symbol,pos2(rect.left()+20.0,rect.center().y),theme::tint(ink(),p_accent(),on).gamma_multiply(dim));
    p.text(pos2(rect.left()+36.0,rect.center().y),Align2::LEFT_CENTER,caption,FontId::proportional(fs(12.0)),
        ink().gamma_multiply(dim));
    hit.on_hover_text(toolbar_hint(ui,hint)).clicked() && enabled
}

fn panel_title(ui:&mut Ui,title:&str) {
    ui.label(RichText::new(title).strong().size(fs(16.0)));
}

/// Playlist mode: an icon and its name.
fn mode_button(ui:&mut Ui,symbol:Icon,label:&str,on:bool)->Response {
    // the tools are icons; their names are in the hints
    let compact=true;
    let width=if compact {38.0} else {ui.painter().layout_no_wrap(label.to_owned(),egui::TextStyle::Button.resolve(ui.style()),ink()).size().x+50.0};
    let hit=ui.add(state_button("",on).min_size(vec2(width,ui.spacing().interact_size.y)));
    let color=ui.style().interact_selectable(&hit,on).text_color();
    let center=hit.rect.center().y;
    if compact {
        icon(ui.painter(),symbol,pos2(hit.rect.center().x,center),color);
        return hit.on_hover_ui(|ui| {ui.label(label);});
    }
    icon(ui.painter(),symbol,pos2(hit.rect.left()+22.0,center),color);
    ui.painter().text(pos2(hit.rect.left()+38.0,center),egui::Align2::LEFT_CENTER,label,egui::TextStyle::Button.resolve(ui.style()),color);
    hit
}

/// Editor button of the header: an icon with its name, or the icon alone in a narrow window.
fn header_tool(ui:&mut Ui,symbol:Icon,label:&str,hint:&str,on:bool,wide:bool)->bool {
    let font=egui::TextStyle::Button.resolve(ui.style());
    let width=if wide {ui.painter().layout_no_wrap(label.to_owned(),font.clone(),ink()).size().x+40.0} else {38.0};
    let hit=ui.add(state_button("",on).min_size(vec2(width,ui.spacing().interact_size.y)));
    let color=ui.style().interact_selectable(&hit,on).text_color();
    let center=hit.rect.center().y;
    icon(ui.painter(),symbol,pos2(if wide {hit.rect.left()+19.0} else {hit.rect.center().x},center),color);
    if wide {ui.painter().text(pos2(hit.rect.left()+33.0,center),egui::Align2::LEFT_CENTER,label,font,color);}
    let hint=toolbar_hint(ui,hint);
    // the name only when the hint does not already say it
    let text=if wide || hint.to_lowercase().contains(&label.to_lowercase()) {hint.to_string()} else {format!("{label} · {hint}")};
    let hit=hit.on_hover_text(text);
    hit.clicked()
}

/// Mute / solo: filled with its own colour while it is on.
fn toggle(ui:&mut Ui,label:&str,on:bool,color:Color32)->Response {
    let font=FontId::proportional(fs(11.0));
    let width=ui.painter().layout_no_wrap(label.to_owned(),font.clone(),ink()).size().x+14.0;
    let (rect,hit)=ui.allocate_exact_size(vec2(width.max(26.0),22.0),Sense::click());
    ui.painter().rect_filled(rect,rr(5.0),if on{color}else{theme::INSET().gamma_multiply(0.75)});
    ui.painter().rect_stroke(rect,rr(5.0),Stroke::new(1.0,if hit.hovered(){ink()}else{theme::MID()}));
    ui.painter().text(rect.center(),Align2::CENTER_CENTER,label,font,if on{theme::DARK_INK()}else{ink()});
    hit
}

/// The slider of the workspace: a filled rail with a round knob; upright when it is taller than wide.
/// `middle`: the fill starts at the middle, for pan.
pub(in crate::ui) fn rail_slider(ui:&mut Ui,value:&mut f32,min:f32,max:f32,size:egui::Vec2,color:Color32,middle:bool)->Response {
    let (area,mut hit)=ui.allocate_exact_size(size,Sense::click_and_drag());
    let upright=size.y>size.x;
    let rail=if upright {Rect::from_center_size(area.center(),vec2(6.0,area.height()-12.0))}
        else {Rect::from_center_size(area.center(),vec2(area.width()-12.0,6.0))};
    if let Some(point)=hit.interact_pointer_pos().filter(|_|hit.dragged()||hit.clicked()) {
        let t=if upright {(rail.bottom()-point.y)/rail.height()} else {(point.x-rail.left())/rail.width()};
        let next=min+t.clamp(0.0,1.0)*(max-min);
        if next!=*value {*value=next;hit.mark_changed();}
    }
    let at=|v:f32| {
        let t=((v-min)/(max-min)).clamp(0.0,1.0);
        if upright {pos2(rail.center().x,rail.bottom()-rail.height()*t)} else {pos2(rail.left()+rail.width()*t,rail.center().y)}
    };
    let (knob,from)=(at(*value),at(if middle {(min+max)*0.5} else {min}));
    ui.painter().rect_filled(rail,3.0,theme::INSET());
    ui.painter().rect_stroke(rail,3.0,Stroke::new(1.0,theme::MID()));
    let fill=if upright {Rect::from_x_y_ranges(rail.x_range(),knob.y.min(from.y)..=knob.y.max(from.y))}
        else {Rect::from_x_y_ranges(knob.x.min(from.x)..=knob.x.max(from.x),rail.y_range())};
    ui.painter().rect_filled(fill,3.0,color);
    ui.painter().circle_filled(knob,if hit.hovered()||hit.dragged(){7.5}else{6.5},ink());
    hit
}

fn album_stereo_meter(ui:&mut Ui,peak:[f32;2],width:f32,height:f32) {
    let (rect,_)=ui.allocate_exact_size(vec2(width,height),Sense::hover());
    for (i,level) in peak.into_iter().enumerate(){
        let row=Rect::from_min_size(rect.min+vec2(16.0,i as f32*height*0.5),vec2(width-16.0,height*0.5-3.0));
        ui.painter().text(pos2(rect.left(),row.center().y),Align2::LEFT_CENTER,if i==0{"L"}else{"R"},FontId::proportional(fs(9.0)),muted());
        ui.painter().rect_filled(row,2.0,p_bg());
        ui.painter().rect_stroke(row,2.0,Stroke::new(1.0,muted().gamma_multiply(0.35)));
        ui.painter().rect_filled(Rect::from_min_size(row.min,vec2(row.width()*level.clamp(0.0,1.0).sqrt(),row.height())),2.0,if level>0.97{RED}else{p_accent()});
    }
}

fn album_vertical_meter(ui:&mut Ui,peak:[f32;2],height:f32){
    let (rect,_)=ui.allocate_exact_size(vec2(18.0,height),Sense::hover());
    for (i,level) in peak.into_iter().enumerate(){
        let bar=Rect::from_min_size(rect.min+vec2(i as f32*9.0,0.0),vec2(6.0,height));
        ui.painter().rect_filled(bar,2.0,theme::INSET());
        ui.painter().rect_stroke(bar,2.0,Stroke::new(1.0,theme::MID().gamma_multiply(0.7)));
        let h=height*level.clamp(0.0,1.0).sqrt();
        ui.painter().rect_filled(Rect::from_min_size(pos2(bar.left(),bar.bottom()-h),vec2(6.0,h)),2.0,if level>0.97{RED}else{p_accent()});
    }
}
