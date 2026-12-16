# Winteria Daw

DAW written from scratch in Rust: own audio engine, synths, step sequencer, piano roll, arrangement, mixer, project files, WAV export.

The Rust crate is `winteria_daw`; the desktop executable is `WinteriaDaw.exe`.
Existing `.synthesia` projects remain compatible.

## Project layout
- `src/audio_engine/`: realtime playback, audio devices and WAV export.
- `src/instruments/`: synths, drums and sampler.
- `src/project.rs`: project persistence, patterns, scenes and sample loading.
- `src/arrangement.rs`, `src/session.rs`: timeline clips and clip launcher.
- `src/ui/`: desktop/mobile interface, editors and shared theme.

## Stack (and why)
The machine has no MSVC / g++ / CMake / JUCE, so C++/JUCE was not possible. Chosen instead:
Rust (gnu toolchain) + `cpal` (WASAPI audio) + `egui/eframe` (UI) + `hound` (WAV) + `midir` (MIDI in).
VST3 hosting is **not implemented** (needs the VST3 SDK + a C++ toolchain) - planned for the next stage.

## Build & run (Windows)
```
set PATH=%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;%PATH%
cargo run --release            :: start the DAW (run from this folder; samples\ is created here)
cargo test                     :: unit tests (engine, export round-trip, save/load)
cargo run --release -- --play-test   :: headless test through the real audio device
```
`Cargo.lock` pins crates that would otherwise need a full MinGW `dlltool`; `vendor/webbrowser` is a no-op stub for the same reason.

## Keys
Desktop opens in the portrait workspace ported from Winteria 1.0.171. The
**Вертикальный / Альбомный** switch changes between this workspace
and its horizontal version without reopening the project. Landscape uses the
same editors and audio engine inside the Modern Solid desktop workspace: graphite-blue
surfaces, cyan accents, a Multi Playlist header, a horizontal track strip above the bottom dock,
with left/right arrows, a position slider and mouse-wheel scrolling. Playlist selection
and Playlist options occupy their own navigation row immediately above the timeline ruler.
a permanent two-column browser on the left and a compact editing toolbar on the right.
Multi Playlist reuses the existing independent scene arrangements: create, rename,
duplicate and switch without changing the `.wd` format. Mode selection remains in Project.
The bottom dock shows recording, tempo, a live FFT spectrum, transport, time and L/R meters.
The floating Mixer button opens a sheet from below: pinned Master, horizontally scrolling
channel cards and the selected bus's FX chain with bypass, plugin editing and drag/drop.
Instrument and effect editors are movable windows. MIDI clips open a left Piano Roll,
which embeds the classic PC editor in landscape mode, including its note tools,
quantize, chords, scale helpers, inspector and velocity/pan/chance lanes.
drum clips open the vertical Drum Rack and audio clips open a waveform/settings drawer
on the right. Track Settings also opens in the right sidebar.
In the landscape browser, click a sound to listen and show its waveform, WAV details,
Play/Stop and preview volume below the list. Click the waveform to audition from that
point; double-click a sound to use it, or drag it onto the Playlist.
Audio Stretch renders a new resampled WAV into `samples/Edits` and preserves the source;
this uses rate conversion, so pitch and duration are linked. Gain, pitch, reverse and
fades use the existing clip engine. Classic and mobile retain their layouts.
Ctrl+mouse wheel zooms the Playlist timeline around the
pointer; Ctrl+Shift+mouse wheel changes track height. The grid uses Ocean surfaces
and lines too.
The PC landscape Piano Roll starts in Draw: an empty-grid click places a note
immediately, and double-clicking never enables Select. Use Select or Ctrl+A
explicitly, then Draw to return to placing notes.
The landscape Playlist also shares the classic PC Edit menu (selection by type,
pitch, slicing, repeat, quantize, duplicate and delete). Its toolbar adds
Draw/Move (1), Select, Cut (2), grid, timeline zoom, track height and clipboard.
Shift-click adds/removes clips; drag a selected clip to move the group and
Ctrl/Alt-drag to make independent copies. Drag the left edge to trim the start
without shifting its content. Ctrl+C/X/V copies, cuts and pastes at the playhead.
Landscape clips use the classic PC renderer too: coloured title bars, tinted
bodies, MIDI note previews, audio waveforms, fades and compact track labels.
The playhead uses the classic line/halo/trail drawing with an amber accent.
Landscape controls have short hover/press transitions, clip highlights and
110 ms popup entrances; mixer and drum drawers use 120 ms transitions.
The landscape Piano Roll header has a **Виджеты** catalog. Add MIDI clip preview,
scale checking, note/chord information, playback notes or velocity cards to an
animated sidebar inside the editor. Drag card handles to reorder, or use arrows;
collapse, hide or remove cards individually. Hidden cards remain in the catalog.
The sidebar gives its space back to the editor when all cards are hidden or removed.
Widget choices and order are saved locally in `piano_widgets.json`.
**Классический** opens the legacy desktop interface. The selection
is remembered in `desktop_layout.txt`; a fresh install defaults to portrait.
Keyboard/MIDI input, saving, WAV export and desktop audio remain available in
both views. The portrait Playlist stays vertical on a wide monitor too.
For a one-off launch, `WINTERIA_LAYOUT=portrait` or `WINTERIA_LAYOUT=landscape`
overrides the saved selection; `WINTERIA_LAYOUT=classic` opens the legacy view.

In the PC landscape studio, toolbar shortcuts use **Ctrl+Alt**: **P** project,
**V** views, **O** Playlist options, **B** browser, **L** Auto Play, **S** selection
tool, **T** tempo, **C** metronome, **A** automation, **M** microphone recording,
**R** MIDI recording, **Home** stop, and **Left/Right** previous/next bar.
Space plays/pauses; Ctrl+Z / Ctrl+Shift+Z undo/redo; Ctrl+D clones selected clips.
Hover a toolbar button to see its shortcut. New toolbar shortcuts are disabled
while typing into a text field and do not repeat while a key is held.

Desktop starts maximized. The horizontal navigation below the header opens
Browse, Playlist, Channel Rack, Piano Roll, Mixer, Session and Plugins. Browser categories wrap into rows above their vertically scrolling content;
click Browse again to collapse the panel. Piano Roll opens with F7; Mixer with F9.
Theme switches at the
navigation row. The look follows the AOS launcher: graphite surfaces, cyan accent, rounded pill controls (AOS Night / AOS Day).

Device cards wrap to the available width and scroll vertically. The chain includes the selected clip's options, followed by the track's
instrument and effects. MIDI clips expose instrument, WAV sound, Piano Roll,
transpose and conversion actions; audio clips expose sample replacement,
gain, reverse, fades and pitch. The same controls remain available on right-click.

Space play/pause; Stop rewinds. Song playback stops at the end when Loop is off.
Z..M lower piano row, Q..P upper piano row (number keys are sharps) - minus/equals change octave - Ctrl+S/O/N/E save/open/new/export.

## Update: themes, plugins, Smart Steps
- Themes: **Dark Graphite** and **Winter Light** (status bar > Theme). **UI Scale** 50-150 % in the same menu; stored in `theme.txt` (`v3,...`; older files still load).
- Plugin Grid Template (`src/ui/plugin_ui.rs`): one adaptive editor (header, presets, graph, knob grid, dry/wet) for every built-in plugin.
- 20 Essentials FX + signature plugins **ViHalla** (12 modes, Shimmer, Freeze, Ducking, Dual Space A/B) and **ViGross** (Reverse, Stutter, volume pattern, Pattern Morph) in `src/fx.rs` / `src/fx_ext.rs`. Old projects load unchanged (`FxSlot::x` defaults to zeros).
- Smart Steps (`src/ui/smart_steps.rs`): per-step Velocity / Pitch / Pan / Slide / Probability for drum lanes, Step Paint, waveform, Morph A/B. Stored in `sequencer::Step` (serde defaults keep old projects valid).
