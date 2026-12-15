//! "Запись экрана": the window of the DAW and the sound of its master output, saved as a video.
//! Windows encodes an MP4 (H.264 + AAC) with Media Foundation; elsewhere ffmpeg does it when it is installed.
use crate::audio_engine::device::Shared;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use web_time::Instant;

const FPS: u64 = 30;

enum Msg {
    /// the number of the video frame (at `FPS`) and the window as it looked then
    Frame(u64, Arc<egui::ColorImage>),
    /// interleaved stereo at the engine rate
    Audio(Vec<f32>),
    Stop,
}

/// Where the recordings are saved.
pub fn folder() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    home.join("Videos").join("Winteria")
}

/// Show that folder in the file manager.
pub fn open_folder() {
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(dir).spawn();
}

fn free_name() -> PathBuf {
    let dir = folder();
    (1..).map(|n| dir.join(format!("winteria-{n}.mp4"))).find(|path| !path.exists()).unwrap_or_else(|| dir.join("winteria.mp4"))
}

pub struct ScreenRecorder {
    tx: Sender<Msg>,
    thread: Option<std::thread::JoinHandle<Result<PathBuf, String>>>,
    started: Instant,
    heard: usize,
    asked: u64,
    last: Option<u64>,
    /// frames the encoder has not taken yet: a slow one skips frames instead of filling the memory
    waiting: Arc<AtomicUsize>,
}

impl ScreenRecorder {
    pub fn start(shared: &Shared, sample_rate: u32) -> Result<Self, String> {
        std::fs::create_dir_all(folder()).map_err(|error| format!("Не создать папку записей: {error}"))?;
        let (tx, rx) = channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let path = free_name();
        let taken = waiting.clone();
        let thread = std::thread::Builder::new().name("screen-rec".into())
            .spawn(move || encode(rx, path, sample_rate, taken))
            .map_err(|error| error.to_string())?;
        let mut heard = 0;
        shared.tap_read(&mut heard);
        Ok(Self { tx, thread: Some(thread), started: Instant::now(), heard, asked: 0, last: None, waiting })
    }

    pub fn seconds(&self) -> u64 { self.started.elapsed().as_secs() }

    /// The encoder gave up by itself; `stop` tells why.
    pub fn failed(&self) -> bool { self.thread.as_ref().is_some_and(|thread| thread.is_finished()) }

    /// Once per UI frame: take the sound and the screenshot that arrived, ask for the next one.
    pub fn tick(&mut self, ctx: &egui::Context, shared: &Shared) {
        let sound = shared.tap_read(&mut self.heard);
        if !sound.is_empty() { let _ = self.tx.send(Msg::Audio(sound)); }
        let now = (self.started.elapsed().as_secs_f64() * FPS as f64) as u64;
        let shot = ctx.input(|input| input.events.iter().rev().find_map(|event| match event {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        }));
        if let Some(image) = shot {
            if self.last.is_none_or(|last| now > last) && self.waiting.load(Ordering::Relaxed) < 4 {
                self.waiting.fetch_add(1, Ordering::Relaxed);
                self.last = Some(now);
                let _ = self.tx.send(Msg::Frame(now, image));
            }
        }
        if now >= self.asked {
            self.asked = now + 1;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        ctx.request_repaint();
    }

    /// Finish the file and give back where it is.
    pub fn stop(mut self) -> Result<PathBuf, String> {
        let _ = self.tx.send(Msg::Stop);
        match self.thread.take().map(|thread| thread.join()) {
            Some(Ok(result)) => result,
            _ => Err("Запись экрана оборвалась".into()),
        }
    }
}

/// What writes the file: frames are BGRA with even sides, sound is 16-bit stereo.
trait Sink {
    fn video(&mut self, bgra: &[u8], frame: u64, frames: u64) -> Result<(), String>;
    fn audio(&mut self, pcm: &[i16]) -> Result<(), String>;
    fn finish(self: Box<Self>) -> Result<(), String>;
}

fn encode(rx: Receiver<Msg>, path: PathBuf, sample_rate: u32, waiting: Arc<AtomicUsize>) -> Result<PathBuf, String> {
    // AAC takes these two rates; anything else is brought to 48 kHz
    let rate = if sample_rate == 44_100 { 44_100 } else { 48_000 };
    let step = f64::from(sample_rate) / f64::from(rate);
    let mut phase = 0.0f64;
    let mut sink: Option<Box<dyn Sink>> = None;
    let mut size = (0usize, 0usize);
    let mut held: Option<(u64, Vec<u8>)> = None;
    let mut early: Vec<i16> = Vec::new();
    let mut sound_frames = 0u64;
    loop {
        let message = rx.recv().unwrap_or(Msg::Stop);
        match message {
            Msg::Audio(samples) => {
                let frames = samples.len() / 2;
                let mut pcm = Vec::with_capacity(frames * 2);
                while (phase as usize) < frames {
                    let at = phase as usize;
                    for side in 0..2 { pcm.push((samples[at * 2 + side].clamp(-1.0, 1.0) * 32767.0) as i16); }
                    phase += step;
                }
                phase -= frames as f64;
                sound_frames += pcm.len() as u64 / 2;
                match sink.as_mut() {
                    Some(sink) => sink.audio(&pcm)?,
                    None => early.extend(pcm),
                }
            }
            Msg::Frame(frame, image) => {
                waiting.fetch_sub(1, Ordering::Relaxed);
                if sink.is_none() {
                    size = (image.size[0] & !1, image.size[1] & !1);
                    let mut new = open_sink(&path, size.0 as u32, size.1 as u32, rate)?;
                    if !early.is_empty() { new.audio(&early)?; early.clear(); }
                    sink = Some(new);
                }
                let Some(sink) = sink.as_mut() else { continue };
                // a window resized while recording is cut or padded to the first size
                let mut bgra = vec![0u8; size.0 * size.1 * 4];
                for y in 0..size.1.min(image.size[1]) {
                    let row = &image.pixels[y * image.size[0]..][..size.0.min(image.size[0])];
                    for (x, pixel) in row.iter().enumerate() {
                        bgra[(y * size.0 + x) * 4..][..4].copy_from_slice(&[pixel.b(), pixel.g(), pixel.r(), 255]);
                    }
                }
                let start = if held.is_none() { 0 } else { frame };
                if let Some((from, old)) = held.replace((start, bgra)) {
                    sink.video(&old, from, frame.saturating_sub(from).max(1))?;
                }
                // no sound device: fill with silence so the two stay together
                let due = frame * u64::from(rate) / FPS;
                if due > sound_frames + u64::from(rate) / 2 {
                    let missing = due - u64::from(rate) / 4 - sound_frames;
                    sink.audio(&vec![0; missing as usize * 2])?;
                    sound_frames += missing;
                }
            }
            Msg::Stop => break,
        }
    }
    let Some(mut sink) = sink else { return Err("Запись слишком короткая".into()) };
    if let Some((from, old)) = held { sink.video(&old, from, 1)?; }
    sink.finish()?;
    Ok(path)
}

#[cfg(windows)]
fn open_sink(path: &std::path::Path, width: u32, height: u32, rate: u32) -> Result<Box<dyn Sink>, String> {
    mf::open(path, width, height, rate).map(|sink| Box::new(sink) as Box<dyn Sink>)
        .map_err(|error| format!("Windows не смог открыть видеокодер: {error}"))
}

#[cfg(windows)]
mod mf {
    use super::{Sink, FPS};
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    pub(super) struct Mp4 {
        writer: IMFSinkWriter,
        video: u32,
        audio: u32,
        rate: u32,
        sound_frames: u64,
    }

    unsafe fn media_type(major: GUID, subtype: GUID) -> windows::core::Result<IMFMediaType> {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &major)?;
        kind.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        Ok(kind)
    }

    pub(super) fn open(path: &std::path::Path, width: u32, height: u32, rate: u32) -> windows::core::Result<Mp4> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None)?;
            let size = (u64::from(width) << 32) | u64::from(height);
            let rates = (FPS << 32) | 1;
            let square = (1u64 << 32) | 1;
            let progressive = MFVideoInterlace_Progressive.0 as u32;

            let out = media_type(MFMediaType_Video, MFVideoFormat_H264)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, 12_000_000)?;
            out.SetUINT32(&MF_MT_INTERLACE_MODE, progressive)?;
            out.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
            out.SetUINT64(&MF_MT_FRAME_RATE, rates)?;
            out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)?;
            let video = writer.AddStream(&out)?;
            let input = media_type(MFMediaType_Video, MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, progressive)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
            input.SetUINT64(&MF_MT_FRAME_RATE, rates)?;
            input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, square)?;
            // positive: the rows go from the top down
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4)?;
            writer.SetInputMediaType(video, &input, None)?;

            let out = media_type(MFMediaType_Audio, MFAudioFormat_AAC)?;
            out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
            out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let audio = writer.AddStream(&out)?;
            let input = media_type(MFMediaType_Audio, MFAudioFormat_PCM)?;
            input.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            input.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
            input.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4)?;
            writer.SetInputMediaType(audio, &input, None)?;

            writer.BeginWriting()?;
            Ok(Mp4 { writer, video, audio, rate, sound_frames: 0 })
        }
    }

    impl Mp4 {
        /// `time` and `length` are in Media Foundation's 100 ns units.
        unsafe fn write(&self, stream: u32, bytes: &[u8], time: u64, length: u64) -> windows::core::Result<()> {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
            let mut at = std::ptr::null_mut();
            buffer.Lock(&mut at, None, None)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(bytes.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time as i64)?;
            sample.SetSampleDuration(length as i64)?;
            self.writer.WriteSample(stream, &sample)
        }
    }

    impl Sink for Mp4 {
        fn video(&mut self, bgra: &[u8], frame: u64, frames: u64) -> Result<(), String> {
            unsafe { self.write(self.video, bgra, frame * 10_000_000 / FPS, frames * 10_000_000 / FPS) }
                .map_err(|error| format!("Видео не записалось: {error}"))
        }
        fn audio(&mut self, pcm: &[i16]) -> Result<(), String> {
            if pcm.is_empty() { return Ok(()); }
            let bytes: Vec<u8> = pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect();
            let frames = pcm.len() as u64 / 2;
            let rate = u64::from(self.rate);
            let time = self.sound_frames * 10_000_000 / rate;
            self.sound_frames += frames;
            unsafe { self.write(self.audio, &bytes, time, frames * 10_000_000 / rate) }
                .map_err(|error| format!("Звук не записался: {error}"))
        }
        fn finish(self: Box<Self>) -> Result<(), String> {
            let result = unsafe { self.writer.Finalize() }.map_err(|error| format!("Файл не закрылся: {error}"));
            drop(self);
            unsafe { let _ = MFShutdown(); }
            result
        }
    }
}

#[cfg(not(windows))]
struct Ffmpeg {
    path: PathBuf,
    child: std::process::Child,
    sound: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    width: u32,
}

#[cfg(not(windows))]
fn open_sink(path: &std::path::Path, width: u32, height: u32, rate: u32) -> Result<Box<dyn Sink>, String> {
    let child = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{width}x{height}")])
        .args(["-r", &FPS.to_string(), "-i", "pipe:0", "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"])
        .arg(path.with_extension("video.mp4"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| "Для записи экрана нужен ffmpeg".to_owned())?;
    let spec = hound::WavSpec { channels: 2, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let sound = hound::WavWriter::create(path.with_extension("wav"), spec).map_err(|error| error.to_string())?;
    Ok(Box::new(Ffmpeg { path: path.to_owned(), child, sound, width }))
}

#[cfg(not(windows))]
impl Sink for Ffmpeg {
    fn video(&mut self, bgra: &[u8], _frame: u64, frames: u64) -> Result<(), String> {
        use std::io::Write;
        debug_assert_eq!(bgra.len() % (self.width as usize * 4), 0);
        let pipe = self.child.stdin.as_mut().ok_or("ffmpeg закрылся")?;
        for _ in 0..frames { pipe.write_all(bgra).map_err(|error| error.to_string())?; }
        Ok(())
    }
    fn audio(&mut self, pcm: &[i16]) -> Result<(), String> {
        for &sample in pcm { self.sound.write_sample(sample).map_err(|error| error.to_string())?; }
        Ok(())
    }
    fn finish(mut self: Box<Self>) -> Result<(), String> {
        drop(self.child.stdin.take());
        let ok = self.child.wait().map_err(|error| error.to_string())?.success();
        self.sound.finalize().map_err(|error| error.to_string())?;
        let (video, sound) = (self.path.with_extension("video.mp4"), self.path.with_extension("wav"));
        let joined = ok && std::process::Command::new("ffmpeg").args(["-y", "-loglevel", "error", "-i"]).arg(&video)
            .arg("-i").arg(&sound).args(["-c:v", "copy", "-c:a", "aac"]).arg(&self.path)
            .status().is_ok_and(|status| status.success());
        if !joined { return Err("ffmpeg не собрал видео".into()); }
        let _ = std::fs::remove_file(video);
        let _ = std::fs::remove_file(sound);
        Ok(())
    }
}
