//! Desktop Album workspace. All editors and controls operate on the shared Project/Shared engine.
use super::*;
mod home;
mod listening;
mod piano_widgets;

const DRUM_OPEN: &str = "album_drum_open";
const MIX_CHANNEL: &str = "album_mixer_selected_bus";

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

impl VinteriaApp {
    pub(super) fn album_workspace(&mut self, ctx: &egui::Context) {
        esc_begin(ctx);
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
        mobile_background(ctx);
        self.album_dock(ctx);
        self.album_message_line(ctx);
        self.m_browser_sidebar(ctx);
        egui::SidePanel::right("album_edit_toolbar").exact_width(72.0).resizable(false)
            .frame(Frame::none().fill(surface_fill()).inner_margin(Margin::symmetric(4.0,6.0))).show(ctx, |ui| {
                mobile_visuals(ui);
                ui.spacing_mut().item_spacing.y=2.0;
                mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_edit_tools").show(ui, |ui| self.album_tool_column(ui,ctx));
            });
        // after the side panels: the bar belongs to the Playlist and ends where its ruler does
        self.album_header(ctx);
        egui::TopBottomPanel::bottom("album_tracks_strip").exact_height(76.0).resizable(false)
            .frame(Frame::none().fill(surface_fill()).inner_margin(Margin { left: 12.0, right: 8.0, top: 8.0, bottom: 4.0 })).show(ctx, |ui| {
                mobile_visuals(ui);
                // cards and buttons share one 48 px row; the scroll bar sits under it
                self.m_playlist_track_strip(ui);
            });
        egui::CentralPanel::default().frame(Frame::none().fill(p_bg()).inner_margin(2.0)).show(ctx, |ui| {
            mobile_visuals(ui);
            let section = self.m_sec;
            self.m_sec = SEC_PLAYLIST;
            self.m_playlist(ui);
            self.m_sec = section;
        });
        self.album_one_left_panel(ctx);
        self.album_mixer_sheet(ctx);
        if self.m_sec == SEC_PIANO {
            let anim=egui::Id::new("album_main_piano_animation");
            if self.m_piano_drawer(ctx, self.project.current_pattern, anim, egui::Id::new("album_main_piano_full")) {
                self.m_sec=SEC_PLAYLIST;
                ctx.animate_bool(anim,false);
            }
        } else if !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("m_track_sheet_open"))).unwrap_or(false) {
            self.m_clip_sheet(ctx);
        }
        self.album_drum_drawer(ctx);
        self.m_track_sheet(ctx);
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
        if !ctx.wants_keyboard_input() && !roll_ui::roll_has_focus(&ctx) && !self.m_clip_piano_open(&ctx) {
            let mut clipboard = None;
            ctx.input_mut(|input| {
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num1) { self.arr.tool = 0; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num2) { self.arr.tool = 1; select = false; self.arr.auto_edit = false; }
                if input.consume_key(egui::Modifiers::NONE, egui::Key::Num3) { self.arr.tool = 2; select = false; self.arr.auto_edit = false; }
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
            ] {
                if mode_button(ui, symbol, label, free && self.arr.tool == tool).on_hover_text(hint).clicked() {
                    self.arr.tool = tool; select = false; self.arr.auto_edit = false;
                }
            }
            if mode_button(ui, Icon::SelectBox, "Выделить", select).on_hover_text("Выделить клипы: веди мышью, подсветятся клетки и клипы под ней").clicked() {
                select = !select; self.arr.tool = 0; self.arr.auto_edit = false;
            }
            let before = self.arr.snap;
            egui::ComboBox::from_id_salt("album_playlist_snap").height(320.0).selected_text(format!("{} · {}", ru("Grid"), ru(grid_label(self.arr.snap))))
                .show_ui(ui, |ui| {
                    for (step, name) in GRID_VALUES.into_iter().chain([(1, "Off")]) { ui.selectable_value(&mut self.arr.snap, step, ru(name)); }
                }).response.on_hover_text("Сетка плейлиста: по ней встают, режутся и тянутся клипы.\nВыделенные клипы подгоняют под неё свой размер");
            if self.arr.snap != before { self.album_grid_changed(&ctx); }
            ui.menu_button(ru("View"), |ui| {
                let mut width = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("m_playlist_bar_width"))).unwrap_or(64.0);
                let mut height = ctx.data(|d| d.get_temp::<f32>(egui::Id::new("m_playlist_lane_shown"))).unwrap_or(72.0);
                ui.label(ru("Timeline zoom"));
                ui.add(egui::Slider::new(&mut width, 28.0..=1024.0).logarithmic(true));
                ui.label(ru("Track height"));
                if ui.add(egui::Slider::new(&mut height, 24.0..=140.0)).changed() {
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
                ui.add_enabled_ui(!self.project.arrangement.tracks.iter().any(|track| track.playlist_locked), |ui| {
                    arrangement_ui::edit_items(ui, &mut self.project, &mut self.arr);
                });
            });
        });
        ctx.data_mut(|d| d.insert_temp(select_id, select));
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
        let mut scene_action=None;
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
                    scene_action=self.album_scene_tools(ui,ctx);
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
        if let Some((kind,index))=scene_action {
            self.m_stop(ctx);
            self.m_playlist_undo_step();
            match kind {0=>self.project.switch_scene(index),1=>{
                self.project.new_scene();
                self.project.scenes[self.project.active_scene].name=format!("Плейлист {}",self.project.scenes.len());
            },_=>self.project.duplicate_scene()}
            self.arr.sel_lane=0;self.arr.sel_clip=None;self.arr.sel.clear();
            self.m_sec=SEC_PLAYLIST;
            ctx.data_mut(|d| {
                d.remove::<usize>(egui::Id::new("m_clip_sheet_selection"));
                d.remove::<bool>(egui::Id::new("m_track_sheet_open"));
                d.insert_temp(egui::Id::new("playlist_return_to_start"),true);
            });
            self.publish_edits();
        }
    }

    /// Drums, mixer and volume next to the program menu, laid out from the right. `tools` is the width of the rest of the bar:
    /// where the captions do not fit beside it, the icons stay.
    fn album_editor_tools(&mut self,right:&mut Ui,ctx:&egui::Context,tools:f32) {
        let width=|label:&str|right.painter().layout_no_wrap(label.to_owned(),egui::TextStyle::Button.resolve(right.style()),ink()).size().x+40.0;
        let needed=["Барабаны","Микшер","Громкость"].map(width).iter().sum::<f32>()+right.spacing().item_spacing.x*4.0;
        let wide=right.available_width()-needed>=tools;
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
        if header_tool(right,Icon::Steps,"Барабаны","Drum Rack",drum,wide) {
            ctx.data_mut(|d|d.insert_temp(egui::Id::new(DRUM_OPEN),!drum));
        }
    }

    /// Arrangement list, its options and "+". Returns what to do with the arrangements: 0 open, 1 new, 2 duplicate.
    fn album_scene_tools(&mut self,ui:&mut Ui,ctx:&egui::Context)->Option<(u8,usize)> {
        let mut scene_action=None;
        let name=self.project.scenes.get(self.project.active_scene).map(|s|s.name.clone()).unwrap_or_else(||"Плейлист 1".into());
        let list_id=egui::Id::new("album_playlists_panel");
        let mut list_open=ctx.data(|d|d.get_temp::<bool>(list_id)).unwrap_or(false);
        // a fixed width, so a long name never moves the rest of the header
        let hit=ui.add_sized(vec2(126.0,ui.spacing().interact_size.y),state_button(RichText::new(name),list_open).truncate())
            .on_hover_text("Список плейлистов");
        if hit.clicked(){list_open=!list_open;ctx.data_mut(|d|d.insert_temp(list_id,list_open));}
        if list_open {
            let mut finished=false;
            let closed=mobile_side_editor(ctx,list_id.with("panel"),"Плейлисты",egui::Align::Max,0.28,|ui| {
                ui.spacing_mut().item_spacing.y=8.0;
                mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_playlists_list").auto_shrink([false,true]).show(ui,|ui| {
                    let size=vec2(ui.available_width(),36.0);
                    ui.label(ru("Rename arrangement"));
                    if let Some(scene)=self.project.scenes.get_mut(self.project.active_scene) {
                        ui.add(egui::TextEdit::singleline(&mut scene.name).desired_width(size.x-12.0));
                    }
                    ui.separator();
                    for (i,scene) in self.project.scenes.iter().enumerate() {
                        let current=i==self.project.active_scene;
                        if ui.add_sized(size,state_button(RichText::new(scene.name.as_str()),current).truncate()).clicked() {
                            if !current {scene_action=Some((0,i));}
                            finished=true;
                        }
                    }
                    ui.separator();
                    if ui.add_sized(size,egui::Button::new(ru("+ New arrangement"))).clicked(){scene_action=Some((1,0));finished=true;}
                    if ui.add_sized(size,egui::Button::new(ru("Duplicate arrangement"))).clicked(){scene_action=Some((2,0));finished=true;}
                });
            });
            if closed || finished {
                ctx.data_mut(|d|d.remove::<bool>(list_id));
                ctx.animate_bool(list_id.with("panel").with("animation"),false);
                ctx.request_repaint();
            }
        }
        if ui.button("+").on_hover_text(ru("New arrangement")).clicked(){scene_action=Some((1,0));}
        let options_id=egui::Id::new("m_studio_menu_overlay");
        let options_open=ctx.data(|d|d.get_temp::<bool>(options_id))==Some(true);
        if ui.add(state_button("Опции",options_open)).on_hover_text("Опции плейлиста · Ctrl+Alt+O").clicked() {
            ctx.data_mut(|d| {if options_open {d.remove::<bool>(options_id);}else{d.insert_temp(options_id,true);}});
        }
        scene_action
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
        egui::TopBottomPanel::bottom("album_message_line").exact_height(24.0).resizable(false)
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
    }

    fn album_fx_window(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new("album_fx_modal");
        let Some((bus,index))=ctx.data(|d|d.get_temp::<(usize,usize)>(id))else{return;};
        let chain=if bus==NUM_INSERTS{&mut self.project.master_chain}else if let Some(chain)=self.project.insert_fx.get_mut(bus){chain}else{return;};
        let Some(slot)=chain.get_mut(index).filter(|s|!s.empty)else{ctx.data_mut(|d|d.remove::<(usize,usize)>(id));return;};
        let mut open=!esc_layer(ctx,id);
        egui::Window::new(slot.kind.name()).id(id).open(&mut open).movable(true).resizable(true).default_size(vec2(640.0,430.0)).collapsible(false).show(ctx,|ui| {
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
            ui.label(RichText::new(format!("Piano Roll · {name}")).strong().color(p_accent()));
            if let Some(track)=self.project.arrangement.tracks.get_mut(lane) {
                toggle_button(ui,&mut track.mute,"M").on_hover_text(ru("Mute the track"));
                toggle_button(ui,&mut track.solo,"S").on_hover_text(ru("Solo the track"));
                toggle_button(ui,&mut track.arm,"Запись").on_hover_text(ru("Arm for recording"));
            }
            ui.separator();
            if ui.button(ru("Play / Pause")).clicked(){
                if self.m_transport_playing(&ctx){self.m_pause(&ctx);}
                else{self.m_start_playback(&ctx,false,pattern,true);}
            }
            if ui.button(ru("Stop")).clicked(){self.m_stop(&ctx);}
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {
                close=close_button(ui);
                if ui.button(ru(if full{"Restore"}else{"Full view"})).clicked(){ctx.data_mut(|d|d.insert_temp(full_id,!full));}
                self.album_piano_widget_button(ui);
            });
        });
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
                    if studio_icon(ui,40.0,Icon::Record,self.record,"Arm recording").clicked(){self.m_toggle_studio_record(ctx);}
                    let playing=self.m_transport_playing(ctx);
                    if studio_icon(ui,40.0,if playing{Icon::Pause}else{Icon::Play},true,"Play / Pause · Space").clicked(){self.m_toggle_play(ctx);}
                    self.m_dock_transport_buttons(ui,ctx);
                    ui.add_space(6.0);
                    self.m_studio_tempo(ui,68.0,true,false);
                    ui.add_space(10.0);
                    let width=(ui.available_width()-250.0).max(60.0);
                    self.album_seek_bar(ui,ctx,width);
                    ui.add_space(8.0);
                    let tick=self.shared.position.load(Ordering::Relaxed);
                    let seconds=tick as f64 / crate::sequencer::PPQ as f64 * 60.0 / self.project.bpm as f64;
                    ui.label(RichText::new(format!("{:02}:{:02}.{:02}",seconds as u64/60,seconds as u64%60,(seconds.fract()*100.0)as u64)).monospace().size(fs(16.0)));
                    let peak=self.shared.peak(crate::mixer::NUM_STRIPS);
                    album_stereo_meter(ui,peak,100.0,26.0);
                });
            });
        let pass=ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("m_studio_transport_rect"),dock.response.rect);
            d.insert_temp(egui::Id::new(PLAYLIST_DOCK_PASS),pass);
        });
    }

    /// Song position: click or drag to move the playhead; bar ticks along the track.
    fn album_seek_bar(&mut self,ui:&mut Ui,ctx:&egui::Context,width:f32) {
        let bars=self.m_studio_transport_bars().max(1);
        let total=(bars*TICKS_PER_BAR).max(1);
        let (rect,resp)=ui.allocate_exact_size(vec2(width,28.0),Sense::click_and_drag());
        let track=Rect::from_center_size(rect.center(),vec2(rect.width()-12.0,6.0));
        let tick=self.shared.position.load(Ordering::Relaxed).min(total);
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

    /// The column on the right: undo, and below it what can be done with the selected clips.
    /// Undo never moves; the rest shows only while something is selected.
    fn album_tool_column(&mut self,ui:&mut Ui,ctx:&egui::Context) {
        if toolbar_requested(ctx,"Select clips") {
            let id=egui::Id::new("m_playlist_select");
            let on=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false) && !self.arr.auto_edit;
            ctx.data_mut(|d|d.insert_temp(id,!on));
            self.arr.auto_edit=false;self.arr.tool=0;self.arr.sel_clip=None;self.arr.sel.clear();
        }
        let undo=column_tool(ui,Icon::Undo,"Отменить","Undo",false,!self.undo.is_empty());
        let redo=column_tool(ui,Icon::Redo,"Вернуть","Redo",false,!self.redo.is_empty());
        if undo {self.undo();}
        if redo {self.redo();}
        if undo || redo {self.arr.sel_clip=None;self.arr.sel.clear();self.arr.msg.clear();}

        let selection=self.arr.selection();
        if selection.is_empty() || selection.iter().any(|&index|index>=self.project.arrangement.clips.len()) {return;}
        let free=selection.iter().all(|&index|self.project.arrangement.tracks.get(self.project.arrangement.clips[index].lane)
            .is_some_and(|track|!track.playlist_locked));
        ui.separator();
        if let [index]=selection[..] {
            let clip=self.project.arrangement.clips[index];
            if clip.audio && column_tool(ui,Icon::Settings,"Клип","Audio clip settings",false,true) {
                self.m_open_playlist_clip(ctx,index);
            }
            let step=self.arr.snap.max(1);
            for (symbol,caption,label,len) in [
                (Icon::Plus,"Длиннее","Extend clip",clip.len.saturating_add(step)),
                (Icon::Minus,"Короче","Shorten clip",clip.len.saturating_sub(step).max(1)),
            ] {
                let changed=crate::arrangement::Clip {len,..clip};
                let valid=free && len!=clip.len && self.project.arrangement.can_place(&changed,Some(index));
                if column_tool(ui,symbol,caption,label,false,valid) {
                    self.m_playlist_undo_step();
                    self.project.arrangement.clips[index]=changed;
                }
            }
        }
        if selection.iter().any(|&index|self.project.arrangement.clips[index].audio)
            && column_tool(ui,Icon::Keys,"В MIDI","Собрать выделенные звуки в один MIDI-клип",false,free) {
            self.m_playlist_undo_step();
            match crate::bounce::audio_clips_to_midi(&mut self.project,&selection) {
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
            return;
        }
        if column_tool(ui,Icon::CloneClips,"Дубль","Clone clips",false,free) {
            self.m_playlist_undo_step();
            self.arr.msg.clear();
            arrangement_ui::duplicate_selection(&mut self.project,&mut self.arr);
            if let Some(clip)=self.arr.sel_clip.and_then(|index|self.project.arrangement.clips.get(index)) {
                ctx.data_mut(|d|d.insert_temp(egui::Id::new("m_playlist_reveal_tick"),clip.start));
            }
        }
        if column_tool(ui,Icon::Trash,"Удалить","Delete selected clip · Delete",false,free) {
            self.m_playlist_undo_step();
            arrangement_ui::delete_selection(&mut self.project,&mut self.arr);
            self.arr.sel_clip=None;self.arr.sel.clear();
            ctx.data_mut(|d|d.remove::<usize>(egui::Id::new("m_clip_sheet_selection")));
        }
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
        let close=mobile_side_editor(ctx,egui::Id::new("album_export_settings"),"Экспорт WAV",egui::Align::Min,0.28,|ui| {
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
                ui.checkbox(&mut self.export.only_picked,"Только выбранные дорожки").on_hover_text("Остальные дорожки в файле будут молчать, проект не изменится");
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
                            ui.checkbox(&mut self.export.pick[lane],self.project.arrangement.tracks[lane].name.as_str());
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
            });
        });
        if close {self.export.open=false;self.export.result.clear();}
        if save {self.start_export_file();}
    }

    /// F1: the keys that work in this workspace.
    pub(in crate::ui) fn album_help_panel(&mut self,ctx:&egui::Context) {
        const KEYS:&[(&str,&[(&str,&str)])]=&[
            ("Проект",&[("Пробел","играть / пауза"),("Home","в начало"),("Ctrl+S","сохранить"),("Ctrl+Shift+S","сохранить как"),
                ("Ctrl+O","открыть"),("Ctrl+N","новый проект"),("Ctrl+E","экспорт WAV"),("Ctrl+Z","отменить"),("Ctrl+Y","вернуть"),("F10","звук и MIDI")]),
            ("Плейлист",&[("1  2  3","рисовать, резать, рука"),("Ctrl+A","выделить все клипы"),("Ctrl+C  X  V","копировать, вырезать, вставить"),
                ("Ctrl+D","дублировать"),("Ctrl+R","повторить ещё раз"),("Ctrl+K","разрезать у курсора"),("Alt+2 3 4 6 8","разрезать на равные части"),
                ("Ctrl+Q","выровнять по сетке"),("Ctrl+M","выключить клип"),("← →","сдвинуть по сетке"),("Shift+↑ ↓","выше / ниже на полтон"),("Delete","удалить")]),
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
                if ui.checkbox(&mut sounds,"Звуки программы").on_hover_text("Заставка, сохранение, экспорт и ошибки. Пока играет проект, они молчат").changed() {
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
                            for frames in [0u32,64,128,256,512,1024] {
                                reopen|=ui.selectable_value(&mut self.buffer_sel,frames,label(frames)).clicked();
                            }
                        });
                    });
                });
                if reopen {
                    self.audio.open_pinned(&self.dev_sel,self.rate_sel,self.buffer_sel);
                    self.rate_sel=self.audio.sample_rate;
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

    fn album_drum_drawer(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(DRUM_OPEN);
        let open=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
        let t=slide_progress(ctx,id.with("animation"),open,0.12);
        if t<=0.0{return;}
        let screen=ctx.screen_rect();
        let width=(screen.width()*0.43).clamp(400.0,700.0).min(screen.width());
        let mut close=false;
        egui::Area::new(id.with("panel")).order(egui::Order::Foreground).constrain(false).movable(false)
            .fixed_pos(pos2(screen.left()-(1.0-t)*width,screen.top())).show(ctx,|ui| {
            side_panel_frame(false).show(ui,|ui| {
                mobile_visuals(ui);ui.set_width(width-24.0);ui.set_min_height(screen.height()-24.0);
                ui.horizontal(|ui| {panel_title(ui,"Drum Rack");ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{close=close_button(ui);});});
                let height=side_panel_body(ui);
                ui.allocate_ui(vec2(width-24.0,height),|ui| {self.m_steps(ui);});
            });
        });
        if close || (open && esc_layer(ctx,id)){ctx.data_mut(|d|d.insert_temp(id,false));}
    }

    pub(super) fn album_instrument_window(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(devices_ui::INSTRUMENT_EDITOR);
        let Some(lane)=ctx.data(|d|d.get_temp::<usize>(id)) else{return;};
        let Some(track)=self.project.arrangement.tracks.get(lane).and_then(|t|t.instrument)else{ctx.data_mut(|d|d.remove::<usize>(id));return;};
        self.inst=instruments_ui::Inst::from_track(track);
        let mut open=!esc_layer(ctx,id);let mut picked=None;
        egui::Window::new(format!("{} · {}",self.project.arrangement.tracks[lane].name,track.name()))
            .id(id.with("desktop_modal")).open(&mut open).default_size(vec2(720.0,500.0)).min_width(400.0)
            .movable(true).resizable(true).collapsible(false).show(ctx,|ui| {
                mobile_visuals(ui);
                picked=instruments_ui::show_mobile(ui,&mut self.project,&mut self.inst,lane);
            });
        if let Some(track)=picked {self.project.arrangement.tracks[lane].instrument=Some(track);self.roll.track=track;self.live_track=track;}
        if !open{ctx.data_mut(|d|d.remove::<usize>(id));}
    }

    pub(super) fn album_track_window(&mut self,ctx:&egui::Context){
        let id=egui::Id::new("m_track_sheet_open");
        if !ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false){return;}
        let Some(track)=self.project.arrangement.tracks.get(self.arr.sel_lane)else{return;};
        let title=format!("Дорожка · {}",track.name);
        let screen=ctx.screen_rect();
        let width=(screen.width()*0.26).clamp(340.0,420.0).min(screen.width()-60.0);
        let mut close=esc_layer(ctx,id);
        let t=album_popup_progress(ctx,id.with("entrance"));
        egui::Area::new(egui::Id::new("album_track_settings_sidebar")).order(egui::Order::Foreground)
            .movable(false).constrain(false).fixed_pos(pos2(screen.right()-width+(1.0-t)*28.0,screen.top())).show(ctx,|ui|{
            ui.set_opacity(t);
            side_panel_frame(true).show(ui,|ui|{
                mobile_visuals(ui);
                ui.set_width(width-24.0);ui.set_min_height(screen.height()-24.0);
                ui.horizontal(|ui|{close|=sheet_title(ui,&title,16.0);});
                ui.separator();
                if self.album_track_actions(ui){close=true;return;}
                ui.separator();
                let height=side_panel_body(ui);
                // Track Settings owns its scrolling panes and needs a finite viewport.
                ui.allocate_ui_with_layout(vec2(width-24.0,height),
                    egui::Layout::top_down(egui::Align::Min),|ui|{
                let mut detail=arrangement_ui::DetailCtx{roll_track:&mut self.roll.track,live_track:&mut self.live_track,inst:&mut self.inst};
                devices_ui::mobile_track_settings(ui,&mut self.project,&mut self.arr,&mut detail,&mut self.plugin_window,&mut self.lib,&self.shared);
                });
            });
            });
        if close{ctx.data_mut(|d|d.insert_temp(id,false));}
        let picker=egui::Id::new(devices_ui::EFFECT_PICKER);
        let presets=egui::Id::new(devices_ui::EFFECT_PRESETS);
        if let Some(target)=ctx.data(|d|d.get_temp::<devices_ui::EffectPresetTarget>(presets)){
            self.m_track_effect_presets(ctx,presets,target);
        }else if ctx.data(|d|d.get_temp::<usize>(picker))==Some(self.arr.sel_lane){
            self.m_track_effect_picker(ctx,picker,self.arr.sel_lane);
        }else{self.m_instrument_panel(ctx);}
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
            ui.horizontal(|ui| {
                mute=ui.add_sized(size,state_button(if muted_track {"Выключена"} else {"Выключить"},muted_track))
                    .on_hover_text(ru(if muted_track {"Enable track"} else {"Disable track"})).clicked();
                soloed=ui.add_sized(size,state_button("Соло",solo)).on_hover_text(ru("Solo the track")).clicked();
            });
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

    pub(super) fn album_audio_editor(&mut self,ctx:&egui::Context,index:usize)->bool {
        let Some(clip)=self.project.arrangement.clips.get(index).copied()else{return true;};
        let screen=ctx.screen_rect();
        let width=(screen.width()*0.28).clamp(380.0,460.0).min(screen.width()-60.0);
        let id=egui::Id::new("album_audio_context");
        let t=album_popup_progress(ctx,id.with("entrance"));
        let mut close=false;
        egui::Area::new(id.with("panel")).order(egui::Order::Foreground)
            .movable(false).constrain(false).fixed_pos(pos2(screen.right()-width+(1.0-t)*28.0,screen.top())).show(ctx,|ui| {
                ui.set_opacity(t);
                side_panel_frame(true).show(ui,|ui| {
                    mobile_visuals(ui);ui.set_width(width-24.0);ui.set_min_height(screen.height()-24.0);
                    let name=self.project.audio_pool.get(clip.pattern).map_or("",|sample|sample.name.as_str());
                    let title=format!("Аудиоклип · {name}");
                    ui.horizontal(|ui|{close=sheet_title(ui,&title,16.0);});
                    ui.separator();
                    mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_audio_controls").auto_shrink([false,true])
                        .max_height(side_panel_body(ui)).show(ui,|ui| {
                        // the length on the slider is forgotten when the clip gets another length elsewhere
                        let length_id=id.with("length");
                        let mut bars=ui.data(|d|d.get_temp::<(usize,u32,f32)>(length_id)).filter(|old|old.0==index && old.1==clip.len)
                            .map_or(clip.len as f32/TICKS_PER_BAR as f32,|old|old.2);
                        let stretch=devices_ui::album_audio_clip(ui,&mut self.project,&mut self.arr,&mut self.lib,&self.shared,index,&mut bars);
                        ui.data_mut(|d|d.insert_temp(length_id,(index,clip.len,bars)));
                        if stretch {
                            match self.album_apply_stretch(index,(bars*TICKS_PER_BAR as f32).round().max(1.0)as u32){
                                Ok(())=>self.status="Audio stretched into a new sample; original file preserved".into(),
                                Err(error)=>self.status=error,
                            }
                        }
                    });
                });
            });
        close || esc_layer(ctx,id)
    }

    fn album_apply_stretch(&mut self,index:usize,len:u32)->Result<(),String>{
        let clip=*self.project.arrangement.clips.get(index).ok_or("Clip no longer exists")?;
        let edited=crate::arrangement::Clip{len,offset:0,warp:self.project.bpm,..clip};
        if !self.project.arrangement.can_place(&edited,Some(index)){return Err("Not enough room: move the next clip first".into());}
        let source=self.project.audio_pool.get(clip.pattern).and_then(|s|s.data.as_ref()).ok_or("Sample is not loaded")?;
        let ref_bpm=if clip.warp>0.0{clip.warp}else{self.project.bpm};
        let offset=(clip.offset as f64/crate::sequencer::PPQ as f64*60.0/ref_bpm as f64*source.rate as f64).round()as usize;
        let frames=(clip.len as f64/crate::sequencer::PPQ as f64*60.0/self.project.bpm as f64*source.rate as f64).round()as usize;
        let target=(len as f64/crate::sequencer::PPQ as f64*60.0/self.project.bpm as f64*source.rate as f64).round()as usize;
        let data=stretch_pcm(source,offset,frames,target)?;
        let dir=std::env::current_dir().map_err(|e|e.to_string())?.join("samples").join("Edits");
        std::fs::create_dir_all(&dir).map_err(|e|e.to_string())?;
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
        let path=dir.join(format!("Stretch-{stamp}.wav"));
        let spec=hound::WavSpec{channels:1,sample_rate:data.rate,bits_per_sample:32,sample_format:hound::SampleFormat::Float};
        let mut writer=hound::WavWriter::create(&path,spec).map_err(|e|e.to_string())?;
        for &sample in &data.mono{writer.write_sample(sample).map_err(|e|e.to_string())?;}
        writer.finalize().map_err(|e|e.to_string())?;
        self.m_playlist_undo_step();
        let pool=self.project.pool_index("Stretched audio",&path.to_string_lossy(),std::sync::Arc::new(data));
        self.project.arrangement.clips[index]=crate::arrangement::Clip{pattern:pool,fade_in:clip.fade_in.min(len),fade_out:clip.fade_out.min(len),..edited};
        Ok(())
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

    fn album_mixer_sheet(&mut self,ctx:&egui::Context) {
        let id=egui::Id::new(MIXER_SHEET);
        let open=ctx.data(|d|d.get_temp::<bool>(id)).unwrap_or(false);
        let t=slide_progress(ctx,id.with("album_animation"),open,0.12);
        if t<=0.0{return;}
        let screen=ctx.screen_rect();
        // the same width as the Piano Roll, on the other side
        let width=(screen.width()*0.72).clamp(600.0,1200.0).min(screen.width());
        let size=vec2(width,screen.height());
        let mut close=open && esc_layer(ctx,id);
        let mut selected=ctx.data(|d|d.get_temp::<usize>(egui::Id::new(MIX_CHANNEL))).unwrap_or(crate::mixer::NUM_STRIPS);
        self.project.insert_fx.resize_with(NUM_INSERTS,Vec::new);
        egui::Area::new(id.with("album_sheet")).order(egui::Order::Foreground).constrain(false).movable(false)
            .fixed_pos(pos2(screen.left()-(1.0-t)*width,screen.top())).show(ctx,|ui| {
            let (rect,_)=ui.allocate_exact_size(size,Sense::click());
            ui.painter().rect_filled(rect,0.0,p_bg());
            ui.painter().line_segment([rect.right_top(),rect.right_bottom()],Stroke::new(1.0,outline()));
            let inner=rect.shrink2(vec2(10.0,8.0));
            let head=Rect::from_min_size(inner.min,vec2(inner.width(),34.0));
            let body=Rect::from_min_max(pos2(inner.left(),head.bottom()+8.0),inner.max);
            let channels=Rect::from_min_size(body.min,vec2(body.width(),(body.height()*0.56).max(230.0).min(body.height())));
            let effects=Rect::from_min_max(pos2(body.left(),channels.bottom()+10.0),body.max);
            let mut part=|ui:&mut Ui,salt:&str,area:Rect,layout:egui::Layout| {
                let mut child=ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(area).layout(layout));
                child.set_clip_rect(area.expand(2.0).intersect(screen));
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

            if effects.height()<60.0 {return;}
            ui.painter().rect_filled(effects,rr(10.0),card_fill());
            ui.painter().rect_stroke(effects,rr(10.0),Stroke::new(1.0,surface_edge()));
            let mut chain=part(ui,"mixer_effects",effects.shrink(10.0),egui::Layout::top_down(egui::Align::Min));
            let insert=if selected>=NUM_CH && selected<crate::mixer::NUM_STRIPS {Some(selected-NUM_CH)}
                else if selected<NUM_CH {self.project.channels[selected].output} else {None};
            chain.horizontal(|ui| {
                ui.label(RichText::new(ru("FX CHAIN")).strong().color(p_accent()));
                if selected<NUM_CH {
                    ui.label(format!("{}  →",self.project.channels[selected].name));
                    egui::ComboBox::from_id_salt("album_fx_bus").selected_text(crate::mixer::output_label(self.project.channels[selected].output)).show_ui(ui,|ui| {
                        ui.selectable_value(&mut self.project.channels[selected].output,None,"Master");
                        for insert in 0..NUM_INSERTS{ui.selectable_value(&mut self.project.channels[selected].output,Some(insert),format!("Инсерт {}",insert+1));}
                    });
                }
                ui.label(RichText::new(insert.map_or_else(||ru("Master effects").to_owned(),|insert|format!("Эффекты инсерта {}",insert+1))).color(muted()));
            });
            chain.add_space(6.0);
            let channel=insert.map_or(MobileMixerChannel::Master,MobileMixerChannel::Insert);
            mobile_scroll(egui::ScrollArea::vertical()).id_salt("album_fx_scroll").auto_shrink([false,false]).show(&mut chain,|ui| {self.m_mixer_slots(ui,channel);});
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
                let name=if master{"Master".to_owned()}else{self.project.channels[index].name.clone()};
                if ui.add_sized([width-14.0,26.0],egui::Button::new(RichText::new(name).size(fs(11.0)).color(if master{on_accent()}else{ink()})).fill(if master{p_accent()}else{lane_col(index).gamma_multiply(0.6)})).clicked(){tapped=true;}
                if !master {ui.add(egui::Slider::new(&mut self.project.channels[index].pan,-1.0..=1.0).show_value(false)).on_hover_text(ru("Pan"));}
                else {ui.label(ru("Output"));}
                let peak=self.shared.peak(index);
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width=(height-135.0).max(75.0);
                    let value=if master{&mut self.project.master_volume}else{&mut self.project.channels[index].volume};
                    ui.add_sized([34.0,(height-135.0).max(75.0)],egui::Slider::new(value,0.0..=1.5).vertical().show_value(false));
                    album_vertical_meter(ui,peak,(height-135.0).max(75.0));
                });
                let value=if master{self.project.master_volume}else{self.project.channels[index].volume};
                ui.label(RichText::new(format!("{:+.1} dB",widgets::db(value))).size(fs(10.0)));
                if !master {ui.horizontal(|ui| {
                    let ch=&mut self.project.channels[index];
                    if toggle(ui,"M",ch.mute,RED).on_hover_text("Выключить канал").clicked(){ch.mute=!ch.mute;}
                    if toggle(ui,"S",ch.solo,AMBER).on_hover_text("Соло").clicked(){ch.solo=!ch.solo;}
                    if ui.button("FX").clicked(){tapped=true;}
                });}
                });
            });
        tapped
    }
}

fn stretch_pcm(source:&crate::project::SampleData,offset:usize,frames:usize,target:usize)->Result<crate::project::SampleData,String>{
    if frames==0 || target==0 || target>12_000_000 || offset>=source.mono.len(){return Err("Invalid or excessively long stretch range".into());}
    let available=frames.min(source.mono.len()-offset);
    let mono=(0..target).map(|i|{
        let x=i as f64/target as f64*frames as f64;
        let a=x.floor()as usize;
        if a>=available{return 0.0;}
        let b=(a+1).min(available-1);
        let t=(x-a as f64)as f32;
        source.mono[offset+a]*(1.0-t)+source.mono[offset+b]*t
    }).collect();
    Ok(crate::project::SampleData{rate:source.rate,mono})
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn stretch_preserves_source_and_resamples_the_selected_range(){
        let src=crate::project::SampleData{rate:8,mono:vec![0.0,0.25,0.5,0.75,1.0,0.75,0.5,0.25]};
        let out=stretch_pcm(&src,2,4,8).unwrap();
        assert_eq!(out.rate,8);assert_eq!(out.mono.len(),8);
        assert_eq!(out.mono[0],0.5);assert_eq!(out.mono[2],0.75);
        assert_eq!(src.mono.len(),8);
        assert!(stretch_pcm(&src,9,4,8).is_err());
        assert!(stretch_pcm(&src,0,4,12_000_001).is_err());
    }
}

/// The same cross closes every panel of the workspace.
pub(super) fn close_button(ui:&mut Ui)->bool {
    ui.add(egui::Button::new(RichText::new("×").size(fs(16.0))).min_size(vec2(32.0,30.0))).on_hover_text("Закрыть · Esc").clicked()
}

/// One cell of the right column: an icon with its name; the whole cell is the button.
fn column_tool(ui:&mut Ui,symbol:Icon,caption:&str,hint:&str,active:bool,enabled:bool)->bool {
    let (rect,hit)=ui.allocate_exact_size(vec2(ui.available_width(),50.0),if enabled {Sense::click()} else {Sense::hover()});
    let on=ui.ctx().animate_bool_with_time(hit.id.with("on"),active,0.12);
    let p=ui.painter();
    if on>0.0 {
        p.rect_filled(rect,rr(10.0),selected_fill().gamma_multiply(on));
    }
    if enabled {control_state(p,rect,rr(10.0),&hit,ink());}
    let dim=if enabled {1.0} else {0.45};
    icon(p,symbol,pos2(rect.center().x,rect.top()+18.0),theme::tint(ink(),p_accent(),on).gamma_multiply(dim));
    p.text(pos2(rect.center().x,rect.bottom()-9.0),Align2::CENTER_CENTER,caption,FontId::proportional(fs(11.0)),
        theme::tint(muted(),ink(),on).gamma_multiply(dim));
    hit.on_hover_text(toolbar_hint(ui,hint)).clicked() && enabled
}

fn panel_title(ui:&mut Ui,title:&str) {
    ui.label(RichText::new(title).strong().size(fs(16.0)));
}

/// Playlist mode: an icon and its name.
fn mode_button(ui:&mut Ui,symbol:Icon,label:&str,on:bool)->Response {
    let width=ui.painter().layout_no_wrap(label.to_owned(),egui::TextStyle::Button.resolve(ui.style()),ink()).size().x+50.0;
    let hit=ui.add(state_button("",on).min_size(vec2(width,ui.spacing().interact_size.y)));
    let color=ui.style().interact_selectable(&hit,on).text_color();
    let center=hit.rect.center().y;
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
    let hit=if wide {hit.on_hover_text(hint)} else {hit.on_hover_ui(|ui| {ui.label(label);ui.label(hint);})};
    hit.clicked()
}

/// Mute / solo: filled with its own colour while it is on.
fn toggle(ui:&mut Ui,label:&str,on:bool,color:Color32)->Response {
    let text=RichText::new(label).strong().color(if on{theme::DARK_INK()}else{ink()});
    ui.add(egui::Button::new(text).fill(if on{color}else{card_fill()}).min_size(vec2(26.0,24.0)))
}

/// Track name inside the clip header band: leaves the fade handles and clip contents visible.
pub(super) fn album_lane_label(p:&egui::Painter,at:Pos2,name:&str,color:Color32) {
    let galley=p.layout_no_wrap(name.to_owned(),FontId::proportional(fs(9.5)),ink());
    let chip=Rect::from_min_size(at,vec2(galley.size().x+14.0,11.5));
    p.rect_filled(chip,3.0,p_bg());
    p.rect_filled(Rect::from_min_size(chip.min+vec2(3.0,2.0),vec2(3.0,7.5)),1.0,color);
    p.galley(pos2(chip.left()+9.0,chip.center().y-galley.size().y*0.5),galley,ink());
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
        ui.painter().rect_filled(bar,2.0,p_bg());
        let h=height*level.clamp(0.0,1.0).sqrt();
        ui.painter().rect_filled(Rect::from_min_size(pos2(bar.left(),bar.bottom()-h),vec2(6.0,h)),2.0,if level>0.97{RED}else{p_accent()});
    }
}
