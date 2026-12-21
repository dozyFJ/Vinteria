//! WASAPI in exclusive mode: Winteria takes the sound card for itself, bypassing the Windows mixer, so a block
//! goes to the card directly (a few milliseconds, like ASIO) with any card and no third-party SDK. Other programs
//! are silent while it plays. Event-driven: the card wakes our thread each period and the whole period is filled.
#![cfg(windows)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use windows::core::HSTRING;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, SPEAKER_FRONT_LEFT, SPEAKER_FRONT_RIGHT, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};
use windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};

/// Names of exclusive outputs in the device list start with this.
pub const EXCLUSIVE_PREFIX: &str = "Эксклюзив: ";

/// How a sample is laid out on the card.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sample {
    F32,
    /// 32-bit container; `valid` bits used (32 or 24)
    I32 { valid: u16 },
    /// packed 3 bytes
    I24,
    I16,
}

impl Sample {
    fn bytes(self) -> u16 {
        match self { Sample::F32 | Sample::I32 { .. } => 4, Sample::I24 => 3, Sample::I16 => 2 }
    }
    fn valid(self) -> u16 {
        match self { Sample::F32 => 32, Sample::I32 { valid } => valid, Sample::I24 => 24, Sample::I16 => 16 }
    }
    /// Writes `src` (interleaved f32) into the card's buffer.
    fn write(self, src: &[f32], dst: &mut [u8]) {
        match self {
            Sample::F32 => for (x, d) in src.iter().zip(dst.chunks_exact_mut(4)) { d.copy_from_slice(&x.to_le_bytes()); },
            Sample::I32 { .. } => for (x, d) in src.iter().zip(dst.chunks_exact_mut(4)) {
                let v = (f64::from(x.clamp(-1.0, 1.0)) * 2_147_483_647.0) as i32;
                d.copy_from_slice(&v.to_le_bytes());
            },
            Sample::I24 => for (x, d) in src.iter().zip(dst.chunks_exact_mut(3)) {
                let v = (f64::from(x.clamp(-1.0, 1.0)) * 8_388_607.0) as i32;
                d.copy_from_slice(&v.to_le_bytes()[..3]);
            },
            Sample::I16 => for (x, d) in src.iter().zip(dst.chunks_exact_mut(2)) {
                let v = (x.clamp(-1.0, 1.0) * 32767.0) as i16;
                d.copy_from_slice(&v.to_le_bytes());
            },
        }
    }
}

fn format(rate: u32, sample: Sample) -> WAVEFORMATEXTENSIBLE {
    let channels = 2u16;
    let block = channels * sample.bytes();
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(block),
            nBlockAlign: block,
            wBitsPerSample: sample.bytes() * 8,
            cbSize: (std::mem::size_of::<WAVEFORMATEXTENSIBLE>() - std::mem::size_of::<WAVEFORMATEX>()) as u16,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: sample.valid() },
        dwChannelMask: SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT,
        SubFormat: if sample == Sample::F32 { KSDATAFORMAT_SUBTYPE_IEEE_FLOAT } else { KSDATAFORMAT_SUBTYPE_PCM },
    }
}

const SAMPLES: [Sample; 5] = [Sample::F32, Sample::I32 { valid: 32 }, Sample::I32 { valid: 24 }, Sample::I24, Sample::I16];

unsafe fn com() {
    // the thread may already be in COM (then this changes nothing)
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
}

unsafe fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}

unsafe fn friendly_name(device: &IMMDevice) -> Option<String> {
    let store = device.OpenPropertyStore(STGM_READ).ok()?;
    let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let text = PropVariantToStringAlloc(&value).ok()?;
    let name = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    name
}

/// Every active output (by its Windows name), looked up on a thread of its own so COM is in a known state.
pub fn outputs() -> Vec<String> {
    std::thread::spawn(|| unsafe {
        com();
        let Ok(list) = enumerator().and_then(|e| e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)) else { return vec![] };
        (0..list.GetCount().unwrap_or(0)).filter_map(|i| list.Item(i).ok()).filter_map(|d| friendly_name(&d)).collect()
    }).join().unwrap_or_default()
}

unsafe fn find(name: &str) -> Option<IMMDevice> {
    let list = enumerator().ok()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
    (0..list.GetCount().ok()?).filter_map(|i| list.Item(i).ok()).find(|d| friendly_name(d).as_deref() == Some(name))
}

/// The rates (of 44.1 / 48 / 88.2 / 96 kHz) the card takes in exclusive mode, with the format for each.
unsafe fn supported(client: &IAudioClient) -> Vec<(u32, Sample)> {
    let mut out = vec![];
    for rate in [44100u32, 48000, 88200, 96000] {
        if let Some(&s) = SAMPLES.iter().find(|&&s| {
            let f = format(rate, s);
            client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &f.Format, None).is_ok()
        }) {
            out.push((rate, s));
        }
    }
    out
}

/// What an open exclusive stream reports back.
pub struct Opened {
    pub rate: u32,
    pub rates: Vec<u32>,
    pub frames: u32,
}

/// A running exclusive output; dropping it stops the card and gives it back to Windows.
pub struct ExclusiveStream {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for ExclusiveStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

pub type Render = Box<dyn FnMut(&mut [f32], usize) + Send>;
/// Makes the renderer once the sample rate is known.
pub type MakeRender = Box<dyn FnOnce(f32) -> Render + Send>;

impl ExclusiveStream {
    /// Opens `name` for Winteria alone at `want_rate` (0 = the card's own) with about `frames` per block (0 = the
    /// card's default period). `render` (made for the rate chosen) fills interleaved stereo f32; `failed` is raised when the card goes away.
    pub fn open(name: &str, want_rate: u32, frames: u32, render: MakeRender, failed: Arc<AtomicBool>) -> Result<(Self, Opened), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<Result<Opened, String>>();
        let name = name.to_owned();
        let stop_thread = Arc::clone(&stop);
        let thread = std::thread::Builder::new().name("winteria-exclusive".into()).spawn(move || unsafe {
            run(&name, want_rate, frames, render, &stop_thread, &failed, &tx);
        }).map_err(|e| e.to_string())?;
        let opened = rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| "звуковая карта не ответила".to_owned())?;
        match opened {
            Ok(o) => Ok((ExclusiveStream { stop, thread: Some(thread) }, o)),
            Err(e) => {
                stop.store(true, Ordering::Release);
                let _ = thread.join();
                Err(e)
            }
        }
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

unsafe fn run(name: &str, want_rate: u32, frames: u32, make: MakeRender, stop: &AtomicBool, failed: &AtomicBool,
    tx: &std::sync::mpsc::Sender<Result<Opened, String>>) {
    com();
    let fail = |msg: String| { let _ = tx.send(Err(msg)); };
    let Some(device) = find(name) else { return fail(format!("нет устройства «{name}»")) };
    let activate = || device.Activate::<IAudioClient>(CLSCTX_ALL, None);
    let Ok(mut client) = activate() else { return fail("устройство не открылось".into()) };
    let formats = supported(&client);
    let Some(&(rate, sample)) = formats.iter().find(|(r, _)| *r == want_rate)
        .or_else(|| formats.iter().find(|(r, _)| *r == 48000)).or_else(|| formats.first()) else {
        return fail("карта не принимает стерео в эксклюзивном режиме (или её занял другой эксклюзив)".into());
    };
    let fmt = format(rate, sample);
    let mut render = make(rate as f32);
    // the period: what was asked for, never below the card's minimum
    let (mut default_p, mut min_p) = (0i64, 0i64);
    let _ = client.GetDevicePeriod(Some(&mut default_p), Some(&mut min_p));
    let mut period = if frames > 0 { (i64::from(frames) * 10_000_000 / i64::from(rate)).max(min_p) } else { default_p.max(min_p) };
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    if let Err(e) = client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, flags, period, period, &fmt.Format, None) {
        // the card wants a period that is a whole number of its own blocks: ask its size and start again
        if e.code() != AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED { return fail(exclusive_error(e.code())); }
        let aligned = client.GetBufferSize().unwrap_or(0);
        period = ((10_000_000.0 * f64::from(aligned) / f64::from(rate)) + 0.5) as i64;
        let Ok(again) = activate() else { return fail("устройство не открылось".into()) };
        client = again;
        if let Err(e) = client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, flags, period, period, &fmt.Format, None) {
            return fail(exclusive_error(e.code()));
        }
    }
    let Ok(event) = CreateEventW(None, false, false, None) else { return fail("нет события".into()) };
    let event = Event(event);
    let Ok(buffer_frames) = client.GetBufferSize() else { return fail("нет буфера".into()) };
    let Ok(out) = client.GetService::<IAudioRenderClient>() else { return fail("нет вывода".into()) };
    if client.SetEventHandle(event.0).is_err() { return fail("нет события".into()) }
    let frames_n = buffer_frames as usize;
    let block = usize::from(fmt.Format.nBlockAlign);
    let mut scratch = vec![0f32; frames_n * 2];
    // a silent first block, so the card has something before the first wake-up
    let mut data = std::ptr::null_mut();
    if out.GetBuffer(buffer_frames).map(|p| data = p).is_ok() {
        std::ptr::write_bytes(data, 0, frames_n * block);
        let _ = out.ReleaseBuffer(buffer_frames, 0);
    }
    // a "Pro Audio" thread: Windows schedules it ahead of ordinary work
    let mut task = 0u32;
    let _mmcss = AvSetMmThreadCharacteristicsW(&HSTRING::from("Pro Audio"), &mut task);
    if let Err(e) = client.Start() { return fail(exclusive_error(e.code())); }
    let _ = tx.send(Ok(Opened { rate, rates: formats.iter().map(|f| f.0).collect(), frames: buffer_frames }));
    while !stop.load(Ordering::Acquire) {
        if WaitForSingleObject(event.0, 2000) != WAIT_OBJECT_0 {
            failed.store(true, Ordering::Relaxed);
            break;
        }
        render(&mut scratch, 2);
        match out.GetBuffer(buffer_frames) {
            Ok(p) => {
                sample.write(&scratch, std::slice::from_raw_parts_mut(p, frames_n * block));
                let _ = out.ReleaseBuffer(buffer_frames, 0);
            }
            Err(_) => {
                failed.store(true, Ordering::Relaxed);
                break;
            }
        }
    }
    let _ = client.Stop();
}

fn exclusive_error(code: windows::core::HRESULT) -> String {
    match code {
        AUDCLNT_E_DEVICE_IN_USE => "карту занял другой эксклюзив (закройте его или отключите «монопольный режим» там)".into(),
        AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => "в Windows запрещён монопольный режим: Звук → Свойства устройства → Дополнительно".into(),
        AUDCLNT_E_UNSUPPORTED_FORMAT => "карта не принимает этот формат".into(),
        c => format!("ошибка карты 0x{:08X}", c.0 as u32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_written_little_endian_and_clipped() {
        let mut b = [0u8; 4];
        Sample::I16.write(&[1.5, -1.0], &mut b);
        assert_eq!(i16::from_le_bytes([b[0], b[1]]), 32767);
        assert_eq!(i16::from_le_bytes([b[2], b[3]]), -32767);
        let mut b = [0u8; 6];
        Sample::I24.write(&[0.5, -0.5], &mut b);
        let v = i32::from_le_bytes([b[0], b[1], b[2], 0]);
        assert_eq!(v, 4_194_303);
        assert_eq!(i32::from_le_bytes([b[3], b[4], b[5], 0xFF]), -4_194_303);
    }

    #[test]
    fn format_block_sizes() {
        let f = format(48000, Sample::I24);
        assert_eq!({ f.Format.nBlockAlign }, 6);
        assert_eq!({ f.Format.nAvgBytesPerSec }, 288_000);
        let f = format(44100, Sample::I32 { valid: 24 });
        assert_eq!({ f.Format.wBitsPerSample }, 32);
        assert_eq!(unsafe { f.Samples.wValidBitsPerSample }, 24);
    }
}
