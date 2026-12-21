#[cfg(target_arch = "wasm32")]
mod web;
pub mod arrangement;
pub mod audio_engine;
pub mod audio_rec;
pub mod updater;
#[cfg(target_os = "android")]
mod android_update;
pub mod beat_tools;
pub mod continuation;
pub mod pack;
pub mod bounce;
pub mod effects;
pub mod fx;
pub mod fx_ext;
pub mod google_auth;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub mod cloud;
pub mod instruments;
pub mod midi_in;
pub mod mixer;
pub mod piano_roll;
pub mod plugin_host;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub mod screen_rec;
pub mod project;
pub mod sequencer;
pub mod session;
pub mod templates;
pub mod theory;
#[cfg(not(target_os = "android"))]
pub mod vst3;
#[cfg(not(target_os = "android"))]
pub mod vst2;

/// `WINTERIA_<name>`, or the old `VINTERIA_<name>` from before the rename.
pub fn env_var(name: &str) -> Option<String> {
    std::env::var(format!("WINTERIA_{name}")).or_else(|_| std::env::var(format!("VINTERIA_{name}"))).ok()
}
pub mod ui;

use audio_engine::device::{AudioIo, Shared};
use audio_engine::Cmd;
use std::sync::Arc;

/// Headless check of the real audio path: opens the default device, plays the demo for a few seconds
/// and reports callback count and peak level.
/// One phase of the stress test: `busy` threads spin while the engine plays `secs` seconds in blocks of 10 ms,
/// paced like a sound card. A block that takes longer than 10 ms is a click the listener would hear.
#[cfg(windows)]
fn stress_phase(project: &Arc<project::Project>, busy: usize, secs: f64, sr: f32, frames: usize, pull_state: bool) -> String {
    use std::sync::atomic::{AtomicBool, Ordering};
    let budget = frames as f64 / sr as f64;
    let stop = Arc::new(AtomicBool::new(false));
    let spinners: Vec<_> = (0..busy)
        .map(|k| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 1.0001f64 + k as f64;
                while !stop.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = (x * 1.000_000_1).sin() + 1.5;
                    }
                }
                x
            })
        })
        .collect();
    let project = Arc::clone(project);
    let render = std::thread::spawn(move || {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetThreadPriority(h: isize, p: i32) -> i32;
            fn GetCurrentThread() -> isize;
        }
        unsafe { SetThreadPriority(GetCurrentThread(), 15) };
        let mut engine = audio_engine::Engine::new(sr);
        engine.set_project(project);
        engine.apply(Cmd::Play);
        let mut buf = vec![0.0f32; frames * 2];
        let blocks = (secs / budget) as usize;
        let mut times = Vec::with_capacity(blocks);
        let mut peak = 0.0f32;
        let start = std::time::Instant::now();
        for b in 0..blocks {
            let t = std::time::Instant::now();
            engine.render(&mut buf);
            times.push(t.elapsed().as_secs_f64());
            peak = buf.iter().fold(peak, |m, x| m.max(x.abs()));
            // wait for the "sound card" to want the next block
            let due = start + std::time::Duration::from_secs_f64((b + 1) as f64 * budget);
            if let Some(wait) = due.checked_duration_since(std::time::Instant::now()) {
                std::thread::sleep(wait);
            }
        }
        (times, peak)
    });
    // the UI thread meanwhile: plugin housekeeping and window messages, like the real program;
    // with `pull_state` it also reads the plugins' settings over and over, as an open editor makes it do
    let mut pulls = 0usize;
    let mut pull_ms = 0.0f64;
    while !render.is_finished() {
        plugin_host::win::pump();
        for i in plugin_host::running().iter() {
            i.main_thread_tick();
            if pull_state {
                let t = std::time::Instant::now();
                let _ = i.state_len();
                pull_ms = pull_ms.max(t.elapsed().as_secs_f64() * 1000.0);
                pulls += 1;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(if pull_state { 5 } else { 30 }));
    }
    let (mut times, peak) = render.join().unwrap_or_default();
    stop.store(true, Ordering::Relaxed);
    for s in spinners {
        let _ = s.join();
    }
    if times.is_empty() {
        return format!("нагрузка {busy}: движок не запустился");
    }
    let avg = times.iter().sum::<f64>() / times.len() as f64;
    let late = times.iter().filter(|t| **t > budget).count();
    times.sort_by(|a, b| a.total_cmp(b));
    let p99 = times[(times.len() * 99 / 100).min(times.len() - 1)];
    let max = times[times.len() - 1];
    let pulled = if pull_state { format!(", настройки плагина прочитаны {pulls} раз (самое долгое {pull_ms:.1} мс)") } else { String::new() };
    format!(
        "{:.1} кГц, буфер {frames}, фоновых потоков {busy}: блоков {}, средняя загрузка {:.0}%, 99% блоков быстрее {:.1} мс, худший {:.1} мс (лимит {:.1} мс), опоздали {} ({:.2}%), пик {:.2}{pulled}",
        sr / 1000.0,
        times.len(),
        avg / budget * 100.0,
        p99 * 1000.0,
        max * 1000.0,
        budget * 1000.0,
        late,
        late as f64 / times.len() as f64 * 100.0,
        peak
    )
}

/// `--asio-test <project> [device]`: the project on a real ASIO device (the first "ASIO: " one, or the one whose name
/// contains `device`), driven like the UI thread drives it: keep_alive, plugin housekeeping and window messages every
/// 16 ms; Play at 3 s, Pause at 7 s, Play again at 9 s, Stop at 14 s. A watchdog thread writes a line every 250 ms
/// (audio blocks done, playing, position, the longest UI frame so far), so a hang shows even if the UI loop is stuck.
/// Serum is left out of the copy that is played.
#[cfg(windows)]
fn asio_test(path: &std::path::Path, want: &str) -> String {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    // "demo": the built-in demo song, no plugins
    let (mut p, _) = if path.as_os_str() == "demo" {
        (project::Project::demo(), Vec::new())
    } else {
        match project::Project::load(path) {
            Ok(v) => v,
            Err(e) => return format!("не открылся проект: {e}"),
        }
    };
    let serum = |r: &plugin_host::PluginRef| (r.path.to_lowercase() + &r.name.to_lowercase()).contains("serum");
    let mut dropped = 0;
    for t in p.arrangement.tracks.iter_mut() {
        if t.plugin.as_ref().is_some_and(serum) {
            t.plugin = None;
            dropped += 1;
        }
    }
    let before = p.master_plugins.len();
    p.master_plugins.retain(|r| !serum(r));
    dropped += before - p.master_plugins.len();
    let shared = Shared::new(Arc::new(p.clone()));
    let mut audio = AudioIo::new(Arc::clone(&shared));
    let device = audio.devices.iter().find(|d| d.starts_with(audio_engine::device::ASIO_PREFIX) && (want.is_empty() || d.to_lowercase().contains(&want.to_lowercase()))).cloned();
    let mut out = format!("проект {}: плагинов Serum убрано {dropped}\nустройства: {:?}\n", path.display(), audio.devices);
    let Some(device) = device else {
        out.push_str("нет такого ASIO-устройства\n");
        return out;
    };
    let t0 = std::time::Instant::now();
    audio.open_pinned(&device, 0, 1024);
    out.push_str(&format!("открыто {device} за {:.0} мс: {} Гц, буфер {}, ошибка {:?}\n", t0.elapsed().as_secs_f64() * 1000.0, audio.sample_rate, audio.buffer_frames, audio.error));
    let _ = std::fs::write("asio_test.txt", &out);
    let log = Arc::new(std::sync::Mutex::new(out));
    let mxcsr_log = Arc::clone(&log);
    let stop = Arc::new(AtomicBool::new(false));
    let worst_ui = Arc::new(AtomicU64::new(0));
    let ui_alive = Arc::new(AtomicU64::new(0));
    let start = std::time::Instant::now();
    let watch = {
        let (shared, stop, worst_ui, ui_alive, log) = (Arc::clone(&shared), Arc::clone(&stop), Arc::clone(&worst_ui), Arc::clone(&ui_alive), Arc::clone(&log));
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                let line = format!(
                    "{:5.2} с: блоков {}, играет {}, позиция {}, загрузка звука {:.0}%, кадров интерфейса {}, худший кадр {} мс\n",
                    start.elapsed().as_secs_f64(),
                    shared.callbacks.load(Ordering::Relaxed),
                    shared.playing.load(Ordering::Relaxed),
                    shared.position.load(Ordering::Relaxed),
                    f32::from_bits(shared.cpu.load(Ordering::Relaxed)),
                    ui_alive.load(Ordering::Relaxed),
                    worst_ui.load(Ordering::Relaxed)
                );
                if let Ok(mut l) = log.lock() {
                    l.push_str(&line);
                    let _ = std::fs::write("asio_test.txt", &*l);
                }
            }
        })
    };
    let script: [(f64, fn() -> Cmd, &str); 4] = [(3.0, || Cmd::Play, "Play"), (7.0, || Cmd::Pause, "Pause"), (9.0, || Cmd::Play, "Play после паузы"), (14.0, || Cmd::Stop, "Stop")];
    let mut next = 0;
    while start.elapsed().as_secs_f64() < 15.0 {
        let frame = std::time::Instant::now();
        if next < script.len() && start.elapsed().as_secs_f64() >= script[next].0 {
            if let Ok(mut l) = log.lock() {
                l.push_str(&format!("{:5.2} с: >>> {}\n", start.elapsed().as_secs_f64(), script[next].2));
            }
            shared.send((script[next].1)());
            next += 1;
        }
        audio.keep_alive();
        // WINTERIA_NO_UI_TICK: after the plugins have started (2 s), the UI loop leaves them alone
        if env_var("NO_UI_TICK").is_none() || start.elapsed().as_secs_f64() < 2.0 {
            plugin_host::win::pump();
            if plugin_host::ui_sync(&mut p, audio.sample_rate as f64) {
                shared.project.store(Arc::new(p.clone()));
            }
        }
        shared.drain_garbage();
        let ms = (frame.elapsed().as_secs_f64() * 1000.0) as u64;
        worst_ui.fetch_max(ms, Ordering::Relaxed);
        ui_alive.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    stop.store(true, Ordering::Relaxed);
    let _ = watch.join();
    let mut out = log.lock().map(|l| l.clone()).unwrap_or_default();
    let _ = mxcsr_log;
    let mx = audio_engine::device::DRIVER_MXCSR.load(Ordering::Relaxed);
    out.push_str(&format!("MXCSR потока драйвера: {:#06x} (исключения замаскированы: {})\n", mx & 0xFFFF, mx & 0x1F80 == 0x1F80));
    out.push_str(&format!("переоткрытий устройства: {}, ошибка {:?}\n", audio.reopens, audio.error));
    for m in plugin_host::take_messages() {
        out.push_str(&format!("  {m}\n"));
    }
    drop(audio);
    out
}

#[cfg(windows)]
fn stress_test(path: &std::path::Path) -> String {
    let (mut p, _) = match project::Project::load(path) {
        Ok(v) => v,
        Err(e) => return format!("не открылся проект: {e}"),
    };
    let start_plugins = |p: &mut project::Project, sr: f64| {
        // start the project's plugins the way the program does, and give them time to load their sounds
        for _ in 0..60 {
            plugin_host::win::pump();
            plugin_host::ui_sync(p, sr);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    start_plugins(&mut p, 48000.0);
    let plugins: Vec<String> = plugin_host::running().iter().map(|i| format!("{} ({})", i.name, i.format.label())).collect();
    let mut out = format!("проект {}: дорожек {}, плагины: {}\n", path.display(), p.arrangement.tracks.len(), if plugins.is_empty() { "нет".into() } else { plugins.join(", ") });
    for m in plugin_host::take_messages() {
        out.push_str(&format!("  {m}\n"));
    }
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    out.push_str(&format!("потоков процессора: {cores}\n"));
    let busy = cores - 1;
    out.push_str(&format!("везде занято {busy} потока процессора посторонней работой, по 8 с на прогон\n"));
    for sr in [44100.0f32, 48000.0] {
        start_plugins(&mut p, sr as f64);
        let project = Arc::new(p.clone());
        for frames in [256usize, 512, 1024] {
            out.push_str(&stress_phase(&project, busy, 8.0, sr, frames, false));
            out.push('\n');
            let _ = std::fs::write("stress_test.txt", &out);
        }
    }
    // does reading a plugin's settings on the UI thread hold up the audio thread?
    out.push_str("блокировки: интерфейс читает настройки плагинов каждые 5 мс во время игры\n");
    let project = Arc::new(p.clone());
    out.push_str(&stress_phase(&project, busy, 8.0, 48000.0, 512, true));
    out.push('\n');
    out
}

fn play_test() {
    let p = Arc::new(project::Project::demo());
    let shared = Shared::new(Arc::clone(&p));
    let audio = AudioIo::new(Arc::clone(&shared));
    if let Some(e) = &audio.error {
        eprintln!("AUDIO ERROR: {e}");
        std::process::exit(2);
    }
    println!("device: {} @ {} Hz (devices: {:?})", audio.device_name, audio.sample_rate, audio.devices);
    shared.send(Cmd::Play);
    let mut peak = 0.0f32;
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        peak = peak.max(shared.peak(crate::mixer::NUM_STRIPS)[0]).max(shared.peak(crate::mixer::NUM_STRIPS)[1]);
    }
    println!(
        "playing={} callbacks={} master_peak={:.3} position_ticks={}",
        shared.playing.load(std::sync::atomic::Ordering::Relaxed),
        shared.callbacks.load(std::sync::atomic::Ordering::Relaxed),
        peak,
        shared.position.load(std::sync::atomic::Ordering::Relaxed)
    );
    shared.send(Cmd::Stop);
    std::thread::sleep(std::time::Duration::from_millis(100));
    if peak < 0.05 {
        eprintln!("FAIL: no audio level detected");
        std::process::exit(1);
    }
    println!("PLAY TEST OK");
}

/// Offline CPU benchmark of the audio engine: renders each template pattern and prints the load.
fn bench() {
    for (name, make) in templates::TEMPLATES.iter().take(2) {
        for pat in 0..3 {
            let mut p = make();
            p.current_pattern = pat;
            let mut e = audio_engine::Engine::new(48000.0);
            e.set_project(Arc::new(p));
            e.play();
            let secs = 10.0;
            let mut buf = vec![0.0f32; 48000 * 10 * 2];
            let t0 = web_time::Instant::now();
            for c in buf.chunks_mut(512) {
                e.render(c);
            }
            let el = t0.elapsed().as_secs_f32();
            let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            // the sound itself, bit for bit: the same number means the same audio
            let hash = buf.iter().fold(0xcbf29ce484222325u64, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x100000001b3));
            println!("{name} pattern {pat}: CPU {:.1}% of one core, peak {peak:.2}, sound {hash:016x}", el / secs * 100.0);
        }
    }
}

fn bench_variant(label: &str, mutate: impl Fn(&mut project::Project)) {
    let mut p = templates::phonk_drift();
    p.current_pattern = 1;
    mutate(&mut p);
    let mut e = audio_engine::Engine::new(48000.0);
    e.set_project(Arc::new(p));
    e.play();
    let mut buf = vec![0.0f32; 48000 * 10 * 2];
    let t0 = web_time::Instant::now();
    for c in buf.chunks_mut(512) {
        e.render(c);
    }
    println!("{label}: CPU {:.1}%", t0.elapsed().as_secs_f32() / 10.0 * 100.0);
}

fn micro() {
    use web_time::Instant;
    let n = 480000usize;
    let sr = 48000.0f32;
    let p = project::Project::default();
    let mut acc = 0.0f32;
    let mut wt = instruments::wavetable::WtSynth::new();
    let t = Instant::now();
    for _ in 0..n { acc += wt.render_sample(&p.wt, sr); }
    println!("wavetable idle: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut an = instruments::analog::AnalogSynth::new();
    let t = Instant::now();
    for _ in 0..n { acc += an.render_sample(&p.analog, sr); }
    println!("analog idle: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut sy = instruments::synth::Synth::new();
    let t = Instant::now();
    for _ in 0..n { acc += sy.render_sample(&p.synth, sr); }
    println!("poly idle: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut b = instruments::bass808::Bass808::new();
    let t = Instant::now();
    for _ in 0..n { acc += b.render_sample(&p.bass, sr); }
    println!("808 idle: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut lim = effects::Limiter::new();
    let t = Instant::now();
    for i in 0..n { let (l, r) = lim.process((i % 7) as f32 * 0.01, 0.0, sr); acc += l + r; }
    println!("limiter: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut d = effects::Delay::new(sr);
    let t = Instant::now();
    for _ in 0..n { let (l, r) = d.process(0.0, 0.0, 30000.0, 0.4); acc += l + r; }
    println!("delay: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    let mut lane = instruments::drums::DrumLane::new();
    let mut rng = audio_engine::dsp::Rng::new(1);
    let t = Instant::now();
    for _ in 0..n { for k in 0..5 { acc += lane.render(k, None, sr, &mut rng); } }
    println!("5 drum lanes idle: {:.0} ns/sample", t.elapsed().as_nanos() as f64 / n as f64);
    println!("({acc})");
}

/// The program icon: a light blue W on a dark blue rounded square.
fn make_icon() -> egui::IconData {
    // assets/winteria.ico is the same picture for the shortcut
    egui::IconData { rgba: include_bytes!("../assets/icon128.rgba").to_vec(), width: 128, height: 128 }
}

/// Windows plays its "ding" when a window gets Alt+key, F10 or a key in the menu mode that Alt / F10 switches on and there is no menu
/// to take it. The program has no native menu, so these messages are answered here and the ding never starts.
#[cfg(windows)]
pub fn silence_system_beeps() {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    static DONE: AtomicBool = AtomicBool::new(false);
    static PREV: AtomicIsize = AtomicIsize::new(0);
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
        fn SetWindowLongPtrW(h: isize, index: i32, new: isize) -> isize;
        fn CallWindowProcW(prev: isize, h: isize, msg: u32, w: usize, l: isize) -> isize;
    }
    unsafe extern "system" fn proc_(h: isize, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            0x0120 => return 0x0001_0000, // WM_MENUCHAR: MNC_CLOSE, no beep
            0x0106 => return 0,           // WM_SYSCHAR: Alt+key text
            0x0112 if (w & 0xFFF0) == 0xF100 => return 0, // WM_SYSCOMMAND / SC_KEYMENU: Alt or F10 opening the (missing) menu
            _ => {}
        }
        let r = CallWindowProcW(PREV.load(Ordering::Relaxed), h, msg, w, l);
        // WM_NCHITTEST answering "nowhere" / "error" makes Windows ding on a click: such a point counts as the window itself
        if msg == 0x0084 && (r == -2 || r == 0) {
            return 1; // HTCLIENT
        }
        r
    }
    if DONE.load(Ordering::Relaxed) {
        return;
    }
    let h = unsafe { GetActiveWindow() };
    if h == 0 {
        return;
    }
    let prev = unsafe { SetWindowLongPtrW(h, -4, proc_ as usize as isize) };
    if prev != 0 {
        PREV.store(prev, Ordering::Relaxed);
        DONE.store(true, Ordering::Relaxed);
    }
}

#[cfg(not(windows))]
pub fn silence_system_beeps() {}

/// The program's own sounds: the start-up one is the phone app's, the others use the same notes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Chime {
    Start,
    Done,
    Saved,
    Error,
}

/// its presence next to the settings switches the sounds off
const SOUNDS_OFF: &str = "sounds_off.txt";

pub fn sounds_on() -> bool {
    !std::path::Path::new(SOUNDS_OFF).exists()
}

pub fn set_sounds(on: bool) {
    let _ = if on { std::fs::remove_file(SOUNDS_OFF) } else { std::fs::write(SOUNDS_OFF, "off") };
}

/// Plays in the background through the system output, apart from the audio engine.
pub fn chime(_kind: Chime) {
    #[cfg(windows)]
    {
        #[link(name = "winmm")]
        extern "system" {
            fn PlaySoundA(sound: *const u8, module: isize, flags: u32) -> i32;
        }
        if !sounds_on() {
            return;
        }
        let wav: &'static [u8] = match _kind {
            Chime::Start => include_bytes!("../assets/winteria_startup.wav"),
            Chime::Done => include_bytes!("../assets/winteria_done.wav"),
            Chime::Saved => include_bytes!("../assets/winteria_saved.wav"),
            Chime::Error => include_bytes!("../assets/winteria_error.wav"),
        };
        // asynchronous, no system sound when it fails, from memory
        unsafe { PlaySoundA(wav.as_ptr(), 0, 1 | 2 | 4) };
    }
}

/// Set attributes of the program's window in the Windows desktop manager. False while the window is not active yet.
#[cfg(windows)]
fn set_window_look(attributes: &[(u32, u32)]) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetActiveWindow() -> isize;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const u8) -> isize;
        fn GetProcAddress(module: isize, name: *const u8) -> *const std::ffi::c_void;
    }
    type SetAttribute = unsafe extern "system" fn(isize, u32, *const u32, u32) -> i32;
    unsafe {
        let window = GetActiveWindow();
        if window == 0 {
            return false;
        }
        let module = LoadLibraryA(b"dwmapi.dll\0".as_ptr());
        if module == 0 {
            return true;
        }
        let address = GetProcAddress(module, b"DwmSetWindowAttribute\0".as_ptr());
        if !address.is_null() {
            let set: SetAttribute = std::mem::transmute(address);
            for (attribute, value) in attributes {
                set(window, *attribute, value, 4);
            }
        }
    }
    true
}

/// Windows 11: the title bar takes the colours of the program (0xRRGGBB) instead of the system accent, and the start-up card
/// gets round corners. Done once per look; older systems ignore it and keep their own title bar.
#[cfg(windows)]
pub fn paint_title_bar(fill: u32, text: u32, edge: u32) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static DONE: AtomicU32 = AtomicU32::new(u32::MAX); // the fill it has now
    // Windows wants 0x00BBGGRR
    let bgr = |c: u32| (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
    // dark buttons, round corners, edge, fill, text
    if DONE.load(Ordering::Relaxed) != fill && set_window_look(&[(20, u32::from(fill & 0xFF < 0x80)), (33, 2), (34, bgr(edge)), (35, bgr(fill)), (36, bgr(text))]) {
        DONE.store(fill, Ordering::Relaxed);
    }
}

#[cfg(not(windows))]
pub fn paint_title_bar(_fill: u32, _text: u32, _edge: u32) {}

/// The system's own grow / shrink animation of the window: off while the start-up card opens to the whole screen.
pub fn window_transitions(_on: bool) {
    #[cfg(windows)]
    set_window_look(&[(3, u32::from(!_on))]);
}

/// The program runs from a private copy of its exe (`live/WinteriaDaw-<pid>.exe`). Windows will not let a build replace an exe
/// that is running, so this keeps `WinteriaDaw.exe` free for `cargo build`: the running copy notices the new file and restarts
/// itself into it (see `WinteriaApp::check_update`). Returns true when the copy was started and this process should end.
#[cfg(not(target_os = "android"))]
fn relaunch_as_live_copy() -> bool {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a.starts_with("--live=")) || crate::env_var("NO_LIVE").is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(dir) = exe.parent() else { return false };
    let live_dir = dir.join("live");
    if std::fs::create_dir_all(&live_dir).is_err() {
        return false;
    }
    // copies of earlier runs: the ones still running refuse to be deleted, which is fine
    if let Ok(rd) = std::fs::read_dir(&live_dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    // a few fixed names, not a new one per run: Windows Firewall (asked when a plugin inside opens a network port)
    // remembers its answer per exe path, so with steady names it asks once per name instead of after every restart
    let Some(copy) = (1..=3).map(|k| live_dir.join(format!("WinteriaDaw-{k}.exe")))
        .find(|copy| !copy.exists() && std::fs::copy(&exe, copy).is_ok()) else { return false };
    std::process::Command::new(&copy).args(args.iter().skip(1)).arg(format!("--live={}", exe.display())).spawn().is_ok()
}

/// Size of the start-up card on the PC.
pub const SPLASH_SIZE: [f32; 2] = [360.0, 200.0];

pub fn desktop_main() -> eframe::Result<()> {
    // a plugin that crashes the program goes on the black list, so the next start does not crash again
    plugin_host::install_crash_watch();
    // the program has no console window: a panic (the UI or the audio thread) would vanish silently and the sound just stops,
    // so every panic is written to winteria_crash.log next to the program
    std::panic::set_hook(Box::new(|info| {
        let t = std::thread::current();
        let line = format!("[thread {}] {}
", t.name().unwrap_or("unnamed"), info);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("winteria_crash.log") {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
    }));
    if std::env::args().any(|a| a == "--micro") {
        micro();
        return Ok(());
    }
    if std::env::args().any(|a| a == "--bench2") {
        bench_variant("baseline", |_| {});
        bench_variant("no master fx", |p| p.master_fx.comp_on = false);
        bench_variant("no master fx/eq", |p| p.master_fx = project::MasterFx::default());
        bench_variant("no delay", |p| { p.delay_return = 0.0; for c in p.channels.iter_mut() { c.delay_send = 0.0; } });
        bench_variant("no patterns notes", |p| { for pt in p.patterns.iter_mut() { pt.notes.clear(); } });
        bench_variant("no notes no drums", |p| { for pt in p.patterns.iter_mut() { pt.notes.clear(); for l in pt.drums.iter_mut() { for s in l.iter_mut() { s.on = false; } } } });
        return Ok(());
    }
    // `--bench-file <project.w3d>`: play the song without a window and print the load, whole and per track
    if let Some(pos) = std::env::args().position(|a| a == "--bench-file") {
        let path = std::env::args().nth(pos + 1).unwrap_or_default();
        let (p, warnings) = project::Project::load(std::path::Path::new(&path)).unwrap_or_else(|e| { eprintln!("LOAD ERROR: {e}"); std::process::exit(1); });
        for w in &warnings { println!("warning: {w}"); }
        let run = |p: &project::Project| -> f32 {
            let mut p = p.clone();
            p.song_mode = true;
            let mut e = audio_engine::Engine::new(48000.0);
            e.set_project(Arc::new(p));
            e.play();
            let secs = 8.0;
            let mut buf = vec![0.0f32; 48000 * 8 * 2];
            let t0 = web_time::Instant::now();
            for c in buf.chunks_mut(512) { e.render(c); }
            t0.elapsed().as_secs_f32() / secs * 100.0
        };
        let arr = &p.arrangement;
        println!("tracks {} clips {} patterns {} pool {} bpm {}", arr.tracks.len(), arr.clips.len(), p.patterns.len(), p.audio_pool.len(), p.bpm);
        for (i, t) in arr.tracks.iter().enumerate() {
            let fx = p.track_insert(i).and_then(|k| p.insert_fx.get(k)).map_or(0, |c| c.iter().filter(|s| !s.empty).count());
            println!("  {i:2} {:?} {:<28} inst {:?} plugin {} clips {} insert-fx {}", t.kind, t.name, t.instrument,
                t.plugin.is_some(), arr.clips.iter().filter(|c| c.lane == i).count(), fx);
        }
        let notes: usize = p.patterns.iter().map(|x| x.notes.len()).sum();
        println!("notes {notes}; master fx {}", p.master_chain.iter().filter(|s| !s.empty).count());
        let all = run(&p);
        println!("ALL: CPU {all:.1}% of one core");
        for i in 0..arr.tracks.len() {
            let mut q = p.clone();
            q.arrangement.tracks[i].mute = true;
            println!("  without track {i:2} {:<28}: {:.1}%", arr.tracks[i].name, run(&q));
        }
        let mut q = p.clone();
        for c in q.insert_fx.iter_mut() { c.clear(); }
        q.master_chain.clear();
        println!("  without any effects: {:.1}%", run(&q));
        return Ok(());
    }
    if std::env::args().any(|a| a == "--bench") {
        bench();
        return Ok(());
    }
    // `--plugin-host <name> <pid>`: the sandbox process of one plugin (started by the program itself)
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--plugin-host") {
        plugin_host::sandbox::child_main();
        return Ok(());
    }
    // `--plugin-test [--sandbox] <file> [<file>...]`: load each plugin, play a chord, write what happened to plugin_test.txt
    #[cfg(windows)]
    if let Some(pos) = std::env::args().position(|a| a == "--plugin-test") {
        let mut report = String::new();
        let sandboxed = std::env::args().any(|a| a == "--sandbox");
        for file in std::env::args().skip(pos + 1).filter(|a| a != "--sandbox") {
            let line = match std::panic::catch_unwind(|| plugin_host::self_test(std::path::Path::new(&file), sandboxed)) {
                Ok(Ok(text)) => text,
                Ok(Err(error)) => format!("{file}: ошибка: {error}"),
                Err(_) => format!("{file}: плагин упал"),
            };
            report.push_str(&line);
            report.push('\n');
            let _ = std::fs::write("plugin_test.txt", &report);
        }
        return Ok(());
    }
    // `--stress <project.w3d>`: the audio engine with the project's plugins, in real time, while other threads load the CPU
    #[cfg(windows)]
    if let Some(pos) = std::env::args().position(|a| a == "--stress") {
        let file = std::env::args().nth(pos + 1).unwrap_or_default();
        let report = stress_test(std::path::Path::new(&file));
        let _ = std::fs::write("stress_test.txt", &report);
        println!("{report}");
        return Ok(());
    }
    // `--asio-test <project> [device]`: Play / Pause / Play on a real ASIO device, watching for a hang
    #[cfg(windows)]
    if let Some(pos) = std::env::args().position(|a| a == "--asio-test") {
        let file = std::env::args().nth(pos + 1).unwrap_or_default();
        let want = std::env::args().nth(pos + 2).unwrap_or_default();
        let report = asio_test(std::path::Path::new(&file), &want);
        let _ = std::fs::write("asio_test.txt", &report);
        println!("{report}");
        plugin_host::quit_now();
    }
    // opens the first exclusive output for a second of silence and reports what the card gave
    if std::env::args().any(|a| a == "--exclusive-test") {
        let p = Arc::new(project::Project::default());
        let shared = Shared::new(Arc::clone(&p));
        let mut audio = AudioIo::new(Arc::clone(&shared));
        let found: Vec<String> = audio.devices.iter().filter(|d| d.starts_with(audio_engine::device::EXCLUSIVE_PREFIX)).cloned().collect();
        println!("exclusive outputs: {found:?}");
        if let Some(name) = found.first().cloned() {
            audio.open_pinned(&name, 0, 128);
            let before = shared.callbacks.load(std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_secs(1));
            let after = shared.callbacks.load(std::sync::atomic::Ordering::Relaxed);
            println!("opened {} @ {} Hz, {} frames ({:.1} ms), blocks in 1 s: {}, error: {:?}", audio.device_name, audio.sample_rate,
                audio.buffer_frames, audio.buffer_frames as f32 * 1000.0 / audio.sample_rate.max(1) as f32, after - before, audio.error);
        }
        std::process::exit(0);
    }
    if std::env::args().any(|a| a == "--play-test") {
        play_test();
        return Ok(());
    }
    if let Some(pos) = std::env::args().position(|a| a == "--export") {
        let args: Vec<String> = std::env::args().collect();
        let input = args.get(pos + 1).unwrap_or_else(|| { eprintln!("Usage: --export <input.w3d> [output.wav]"); std::process::exit(1); });
        let default_out = "export.wav".to_string();
        let output = args.get(pos + 2).unwrap_or(&default_out);
        let aggressive = args.iter().any(|a| a == "--aggressive");
        eprintln!("Loading project: {input}");
        let (mut p, _warnings) = project::Project::load(std::path::Path::new(input)).unwrap_or_else(|e| { eprintln!("LOAD ERROR: {e}"); std::process::exit(1); });
        if aggressive {
            use crate::sequencer::TICKS_PER_BAR;
            eprintln!("Applying aggressive drift phonk settings...");

            // crank 808 distortion — hard drift phonk style
            p.bass.drive = 14.0;
            p.bass.pitch_drop = 16.0;
            p.bass.tone = 2000.0;
            p.bass.decay = 0.5;
            p.bass.sustain = 0.35;
            p.bass.glide_ms = 80.0;

            // master compression: smash it
            p.master_fx.comp_on = true;
            p.master_fx.threshold_db = -6.0;
            p.master_fx.ratio = 8.0;
            p.master_fx.makeup_db = 5.0;
            p.master_fx.low_db = 4.0;
            p.master_fx.high_db = 3.0;

            // master chain: saturator → distortion → clipper
            let mut sat = crate::fx::FxSlot::new(crate::fx::FxKind::Saturator);
            sat.p = [12.0, 1.0, 5000.0, 0.65];
            sat.x[0] = 0.0;
            let mut dist = crate::fx::FxSlot::new(crate::fx::FxKind::Distortion);
            dist.p = [0.6, 3000.0, 0.75, -2.0];
            let mut clip = crate::fx::FxSlot::new(crate::fx::FxKind::Clipper);
            clip.p[0] = -1.5;
            p.master_chain.clear();
            p.master_chain.push(sat);
            p.master_chain.push(dist);
            p.master_chain.push(clip);

            p.master_volume = 0.88;
            p.delay_return = 0.3;
            p.delay_feedback = 0.4;
            p.delay_beats = 0.75;

            // sidechain pump on 808 channel for bounce
            if p.duck.len() > crate::mixer::CH_BASS {
                p.duck[crate::mixer::CH_BASS] = 0.35;
            }

            // duplicate existing clips to make the track longer (loop the arrangement 3x)
            let song_end = p.arrangement.clips.iter().map(|c| c.start + c.len).max().unwrap_or(4 * TICKS_PER_BAR);
            let orig_clips: Vec<crate::arrangement::Clip> = p.arrangement.clips.clone();
            for rep in 1..=2u32 {
                for c in &orig_clips {
                    let mut dup = c.clone();
                    dup.start += song_end * rep;
                    p.arrangement.clips.push(dup);
                }
            }

            // add extra hi-hat density to all patterns for bounce
            for pat in &mut p.patterns {
                if pat.drums.len() > 3 {
                    for i in 0..pat.drums[3].len() {
                        if !pat.drums[3][i].on && i % 2 == 1 {
                            pat.drums[3][i] = crate::sequencer::Step::new(true, 45);
                        }
                    }
                }
                // add perc ghost hits for groove
                if pat.drums.len() > 4 {
                    for i in (0..pat.drums[4].len()).step_by(4) {
                        if !pat.drums[4][i.saturating_add(1).min(pat.drums[4].len() - 1)].on {
                            let idx = (i + 1).min(pat.drums[4].len() - 1);
                            pat.drums[4][idx] = crate::sequencer::Step::new(true, 55);
                        }
                    }
                }
            }
        }
        p.song_mode = true;
        let settings = audio_engine::export::ExportSettings { sample_rate: 44100, depth: audio_engine::export::BitDepth::Pcm24, bars: audio_engine::export::default_bars(&p), tail_secs: 2.0 };
        eprintln!("Rendering {} bars at {} Hz...", settings.bars, settings.sample_rate);
        let data = audio_engine::export::render(&p, &settings);
        audio_engine::export::write_wav(std::path::Path::new(output), &data, &settings).unwrap_or_else(|e| { eprintln!("WRITE ERROR: {e}"); std::process::exit(1); });
        eprintln!("Exported to: {output}");
        return Ok(());
    }
    #[cfg(not(target_os = "android"))]
    if relaunch_as_live_copy() {
        return Ok(());
    }
    // `SYNTHESIA_SIZE=360x780` opens a phone-sized window (with SYNTHESIA_MOBILE=1 it shows the phone layout)
    let forced = std::env::var("SYNTHESIA_SIZE").ok().and_then(|s| {
        let (w, h) = s.split_once('x')?;
        Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
    });
    // the window starts as a small start-up card in the middle of the screen; `WinteriaApp::splash_ui` opens it to full size
    let win_size = forced.unwrap_or(SPLASH_SIZE);
    let min_size = [200.0, 160.0];
    #[cfg(target_arch = "wasm32")]
    return Ok(());
    #[cfg(not(target_arch = "wasm32"))]
    {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(win_size).with_min_inner_size(min_size).with_title("Winteria DAW").with_decorations(false).with_resizable(true).with_icon(std::sync::Arc::new(make_icon())),
        centered: forced.is_none(),
        // Windows composes the window itself, so nothing tears without vsync, while with it every click waits behind 2-3 queued
        // frames. `WinteriaApp::update` limits the frame rate instead.
        vsync: !cfg!(windows),
        ..Default::default()
    };
    // TEMP: trace the start-up on the PC too (boot.txt), to find a hang
    // a start that never reached BOOT OK keeps its trace in last_boot.txt
    if let Ok(prev) = std::fs::read_to_string(BOOT_FILE) {
        if !prev.contains("BOOT OK") {
            let _ = std::fs::write(LAST_BOOT_FILE, &prev);
        }
    }
    let _ = std::fs::remove_file(BOOT_FILE);
    BOOT_TRACE.store(true, std::sync::atomic::Ordering::Relaxed);
    boot_log(&format!("pc start {:?}", std::env::current_exe().ok()));
    eframe::run_native("Winteria DAW", options, Box::new(|cc| { boot_log("window ready"); let a = ui::WinteriaApp::new(cc); boot_log("app created"); Ok(Box::new(a)) }))
    }
}

/// Launch the shared DAW interface from Android’s native activity.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    // the app's private storage is the working directory: samples, theme, recent projects and the hub folder live there
    if let Some(dir) = app.internal_data_path() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::env::set_current_dir(&dir);
    }
    android_panic_hook();
    // the previous start never reached "BOOT OK": keep its log and start in safe mode (no audio, start-up log on screen)
    if let Ok(prev) = std::fs::read_to_string(BOOT_FILE) {
        if !prev.contains("BOOT OK") {
            let _ = std::fs::write(LAST_BOOT_FILE, &prev);
            SAFE_MODE.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let _ = std::fs::remove_file(BOOT_FILE);
    BOOT_TRACE.store(true, std::sync::atomic::Ordering::Relaxed);
    boot_log(&format!("Winteria {} start{}", env!("CARGO_PKG_VERSION"), if safe_mode() { " (safe mode)" } else { "" }));
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let mut options = eframe::NativeOptions::default();
    let activity = app.clone();
    options.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(app);
    }));
    boot_log("eframe::run_native");
    let result = eframe::run_native("Winteria DAW", options, Box::new(move |cc| {
        boot_log("window and GL ready");
        let mut app = ui::WinteriaApp::new(cc);
        boot_log("app created");
        app.android_updater = Some(android_update::Updater::new(activity));
        Ok(Box::new(app))
    }));
    if let Err(error) = result {
        let report = format!("Android window initialization failed: {error}");
        boot_log(&report);
        android_log_error(&report);
    }
    // the activity was destroyed (Android often does this while a file picker or the share sheet is in front).
    // winit cannot create a second event loop in the same process, so a recreated activity would close at once:
    // end the process here and let Android start a fresh one (a pending picker result is delivered to it)
    std::process::exit(0);
}

static BOOT_TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SAFE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const BOOT_FILE: &str = "boot.txt";
pub const LAST_BOOT_FILE: &str = "last_boot.txt";

/// Start-up breadcrumbs on the phone: each step is appended to `boot.txt` right away, so a hard crash (no panic: a native
/// fault, a stack overflow, the audio driver) still leaves the last step that was reached.
pub fn boot_log(step: &str) {
    if !BOOT_TRACE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    use std::io::Write;
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    let ms = START.elapsed().as_secs_f64() * 1000.0;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(BOOT_FILE) {
        let _ = writeln!(f, "{ms:8.1} ms  {step}");
        // forced to disk only before the window works: a line written with plain write survives a crash of the program
        // (only a crash of Windows loses it), and syncing two lines on each of the first 400 frames slowed the start down
        if !step.starts_with("frame") && !step.starts_with("  ") {
            let _ = f.sync_all();
        }
    }
}

/// Stop writing breadcrumbs: the app started and drew a few frames.
pub fn boot_done() {
    if BOOT_TRACE.swap(false, std::sync::atomic::Ordering::Relaxed) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(BOOT_FILE) {
            let _ = writeln!(f, "BOOT OK");
        }
    }
}

/// true when the previous start did not get through: the app then starts without audio and shows the start-up log.
pub fn safe_mode() -> bool {
    SAFE_MODE.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn leave_safe_mode() {
    SAFE_MODE.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// A panic on the phone closes the app without a trace: write it (with a backtrace) to `crash.txt` in the app's storage and to
/// logcat, so the next start can show what happened.
#[cfg(target_os = "android")]
fn android_log_error(report: &str) {
    extern "C" {
        fn __android_log_write(prio: i32, tag: *const std::os::raw::c_char, text: *const std::os::raw::c_char) -> i32;
    }
    if let Ok(text) = std::ffi::CString::new(report.replace('\0', " ")) {
        unsafe {
            __android_log_write(6, c"Winteria".as_ptr(), text.as_ptr());
        }
    }
}

#[cfg(target_os = "android")]
fn android_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let t = std::thread::current();
        let bt = std::backtrace::Backtrace::force_capture();
        let report = format!("Winteria {} crashed\n[thread {}] {}\n\n{}", env!("CARGO_PKG_VERSION"), t.name().unwrap_or("unnamed"), info, bt);
        let _ = std::fs::write(ui::CRASH_FILE, &report);
        boot_log(&format!("PANIC: {info}"));
        android_log_error(&report);
    }));
}

/// Route named saves to private app storage until Android file pickers are available.
#[cfg(any(target_os = "android", target_arch = "wasm32"))]
pub mod rfd {
    use std::path::{Path, PathBuf};
    #[derive(Default)]
    pub struct FileDialog {
        directory: PathBuf,
        file_name: Option<String>,
    }
    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn add_filter(self, _name: &str, _ext: &[&str]) -> Self {
            self
        }
        pub fn set_title(self, _t: impl Into<String>) -> Self {
            self
        }
        pub fn set_directory(mut self, directory: impl AsRef<Path>) -> Self {
            self.directory = directory.as_ref().to_path_buf();
            self
        }
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.file_name = Some(name.into());
            self
        }
        pub fn pick_file(self) -> Option<PathBuf> {
            None
        }
        pub fn save_file(self) -> Option<PathBuf> {
            let name = self.file_name?;
            let name = Path::new(&name).file_name()?;
            let path = self.directory.join(name);
            if !path.exists() {
                return Some(path);
            }

            let stem = path.file_stem()?.to_str()?;
            let extension = path.extension()?.to_str()?;
            (2..).map(|number| self.directory.join(format!("{stem}-{number}.{extension}")))
                .find(|candidate| !candidate.exists())
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            None
        }
    }
}
