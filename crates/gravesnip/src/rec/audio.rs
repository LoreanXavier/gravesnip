//! Audio for recordings: WASAPI loopback of the default render device and
//! WASAPI capture of a microphone, each converted to 48 kHz stereo float and
//! placed on the media timeline by its QPC packet time. The engine thread
//! mixes the timelines, pads silence where a source had nothing (loopback
//! sends no packets while nothing plays), and writes 16 bit PCM to the AAC
//! encoder stream.

use super::engine::{Result, Shared};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PWSTR;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::*;

pub const RATE: u32 = 48000;
const WAVE_FORMAT_IEEE_FLOAT: u32 = 3;
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
    windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
/// The mixer stays this far behind the clock so packets that arrive a bit
/// late still land in place.
pub const LAG_HNS: i64 = 1_500_000;
/// Packets within this many frames of where the timeline ends are appended
/// as is; this absorbs timestamp jitter and resampler rounding.
const TOLERANCE: u64 = 960;

#[derive(Clone, Debug)]
pub enum SourceKind {
    System,
    /// Endpoint id; empty means the default capture device.
    Mic(String),
}

#[derive(Default)]
pub(crate) struct Timeline {
    /// 48 kHz frame index of `data[0..2]`.
    front: u64,
    /// Interleaved stereo.
    data: VecDeque<f32>,
}

impl Timeline {
    fn end(&self) -> u64 {
        self.front + (self.data.len() / 2) as u64
    }

    fn push_at(&mut self, pos: u64, frames: &[f32]) {
        let mut frames = frames;
        let end = self.end();
        if pos > end + TOLERANCE {
            let gap = (pos - end) as usize;
            self.data.extend(std::iter::repeat_n(0.0, gap * 2));
        } else if pos + TOLERANCE < end {
            let skip = (end - pos) as usize;
            if skip * 2 >= frames.len() {
                return;
            }
            frames = &frames[skip * 2..];
        }
        self.data.extend(frames.iter().copied());
    }

    /// Adds frames `[start, start + n)` into `out` and forgets them.
    fn take_into(&mut self, start: u64, n: usize, out: &mut [f32], gain: f32) {
        let end = self.end();
        for i in 0..n {
            let idx = start + i as u64;
            if idx >= self.front && idx < end {
                let o = ((idx - self.front) * 2) as usize;
                out[i * 2] += self.data[o] * gain;
                out[i * 2 + 1] += self.data[o + 1] * gain;
            }
        }
        let upto = start + n as u64;
        if upto > self.front {
            let k = ((upto - self.front) as usize).min(self.data.len() / 2);
            self.data.drain(..k * 2);
            self.front += k as u64;
            if self.data.is_empty() {
                self.front = self.front.max(upto);
            }
        }
    }
}

pub(crate) struct Source {
    kind: SourceKind,
    tl: Mutex<Timeline>,
    alive: AtomicBool,
    quit: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Source {
    pub(crate) fn spawn(kind: SourceKind, shared: Arc<Shared>) -> Arc<Source> {
        let s = Arc::new(Source {
            kind,
            tl: Mutex::new(Timeline::default()),
            alive: AtomicBool::new(true),
            quit: AtomicBool::new(false),
            thread: Mutex::new(None),
        });
        let s2 = s.clone();
        let h = std::thread::Builder::new()
            .name("rec-audio".into())
            .spawn(move || {
                let r = unsafe { capture_loop(&s2, &shared) };
                if let Err(e) = r {
                    crate::metrics::note(
                        "recording_audio_error",
                        &format!("{:?}: {}", s2.kind, e.message()),
                    );
                }
                s2.alive.store(false, Ordering::SeqCst);
            });
        *s.thread.lock().unwrap() = h.ok();
        s
    }
    pub(crate) fn is_mic(&self) -> bool {
        matches!(self.kind, SourceKind::Mic(_))
    }
    pub(crate) fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
    pub(crate) fn stop(&self) {
        self.quit.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

#[derive(Clone, Copy)]
struct Format {
    channels: usize,
    rate: u32,
    bits: u16,
    float: bool,
    block: usize,
}

unsafe fn parse_format(wf: *const WAVEFORMATEX) -> Format {
    let w = std::ptr::read_unaligned(wf);
    let mut float = w.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT;
    if w.wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE && w.cbSize >= 22 {
        let ext = std::ptr::read_unaligned(wf as *const WAVEFORMATEXTENSIBLE);
        let sub = ext.SubFormat;
        float = sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
    }
    Format {
        channels: w.nChannels.max(1) as usize,
        rate: w.nSamplesPerSec,
        bits: w.wBitsPerSample,
        float,
        block: w.nBlockAlign as usize,
    }
}

/// Streaming linear resampler to 48 kHz, stereo interleaved.
struct Resampler {
    step: f64,
    pos: f64,
    buf: Vec<f32>,
}

impl Resampler {
    fn new(rate: u32) -> Resampler {
        Resampler {
            step: rate as f64 / RATE as f64,
            pos: 0.0,
            buf: Vec::new(),
        }
    }
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < 1e-9 {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let frames = self.buf.len() / 2;
        while self.pos + 1.0 < frames as f64 {
            let i = self.pos as usize;
            let f = (self.pos - i as f64) as f32;
            for c in 0..2 {
                let a = self.buf[i * 2 + c];
                let b = self.buf[i * 2 + 2 + c];
                out.push(a + (b - a) * f);
            }
            self.pos += self.step;
        }
        let used = (self.pos as usize).min(frames.saturating_sub(1));
        self.buf.drain(..used * 2);
        self.pos -= used as f64;
    }
}

fn to_stereo(fmt: &Format, data: *const u8, frames: usize, out: &mut Vec<f32>) {
    let read = |p: *const u8| -> f32 {
        unsafe {
            match (fmt.float, fmt.bits) {
                (true, 32) => std::ptr::read_unaligned(p as *const f32),
                (true, 64) => std::ptr::read_unaligned(p as *const f64) as f32,
                (false, 16) => std::ptr::read_unaligned(p as *const i16) as f32 / 32768.0,
                (false, 24) => {
                    let b = [0, *p, *p.add(1), *p.add(2)];
                    i32::from_le_bytes(b) as f32 / 2147483648.0
                }
                (false, 32) => std::ptr::read_unaligned(p as *const i32) as f32 / 2147483648.0,
                (false, 8) => (*p as f32 - 128.0) / 128.0,
                _ => 0.0,
            }
        }
    };
    let bps = (fmt.bits / 8) as usize;
    for f in 0..frames {
        let base = unsafe { data.add(f * fmt.block) };
        let l = read(base);
        let r = if fmt.channels > 1 {
            read(unsafe { base.add(bps) })
        } else {
            l
        };
        out.push(l);
        out.push(r);
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

unsafe fn capture_loop(src: &Source, shared: &Shared) -> Result<()> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let en = enumerator()?;
    let (device, loopback) = match &src.kind {
        SourceKind::System => (en.GetDefaultAudioEndpoint(eRender, eConsole)?, true),
        SourceKind::Mic(id) if id.is_empty() => {
            (en.GetDefaultAudioEndpoint(eCapture, eConsole)?, false)
        }
        SourceKind::Mic(id) => (
            en.GetDevice(&windows::core::HSTRING::from(id.as_str()))?,
            false,
        ),
    };
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let base = if loopback {
        AUDCLNT_STREAMFLAGS_LOOPBACK
    } else {
        0
    };
    // Ask WASAPI for 48 kHz stereo float directly; fall back to the mix
    // format and convert here.
    let want = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 2,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let buffer = 1_000_000i64; // 100 ms
    let fmt = if client
        .Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            base | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            buffer,
            0,
            &want,
            None,
        )
        .is_ok()
    {
        parse_format(&want)
    } else {
        let client2: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let mix = client2.GetMixFormat()?;
        let f = parse_format(mix);
        let r = client2.Initialize(AUDCLNT_SHAREMODE_SHARED, base, buffer, 0, mix, None);
        CoTaskMemFree(Some(mix as _));
        r?;
        return run_client(src, shared, client2, f);
    };
    run_client(src, shared, client, fmt)
}

unsafe fn run_client(
    src: &Source,
    shared: &Shared,
    client: IAudioClient,
    fmt: Format,
) -> Result<()> {
    let cap: IAudioCaptureClient = client.GetService()?;
    client.Start()?;
    let mut rs = Resampler::new(fmt.rate);
    let mut tmp = Vec::new();
    let mut out = Vec::new();
    while !src.quit.load(Ordering::SeqCst) && !shared.stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
        loop {
            let n = cap.GetNextPacketSize()?;
            if n == 0 {
                break;
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            let mut qpc = 0u64;
            cap.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
            tmp.clear();
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                tmp.resize(frames as usize * 2, 0.0);
            } else {
                to_stereo(&fmt, data, frames as usize, &mut tmp);
            }
            cap.ReleaseBuffer(frames)?;
            out.clear();
            rs.process(&tmp, &mut out);
            if let Some(t) = shared.clock.media_at(qpc as i64) {
                if t >= 0 && !out.is_empty() {
                    let pos = (t as i128 * RATE as i128 / 10_000_000) as u64;
                    src.tl.lock().unwrap().push_at(pos, &out);
                }
            }
        }
    }
    let _ = client.Stop();
    Ok(())
}

/// Mixes all sources into the encoder's audio stream.
pub(crate) struct Mixer {
    written: u64,
    mix: Vec<f32>,
    pcm: Vec<i16>,
}

impl Mixer {
    pub(crate) fn new() -> Mixer {
        Mixer {
            written: 0,
            mix: Vec::new(),
            pcm: Vec::new(),
        }
    }
    pub(crate) fn written(&self) -> u64 {
        self.written
    }

    /// Writes audio up to media time `upto_hns`.
    pub(crate) fn write(
        &mut self,
        w: &IMFSinkWriter,
        stream: u32,
        shared: &Shared,
        upto_hns: i64,
    ) -> Result<()> {
        if upto_hns <= 0 {
            return Ok(());
        }
        let target = (upto_hns as i128 * RATE as i128 / 10_000_000) as u64;
        let sources: Vec<Arc<Source>> = shared.sources.lock().unwrap().clone();
        while self.written < target {
            let n = ((target - self.written) as usize).min(RATE as usize / 10);
            self.mix.clear();
            self.mix.resize(n * 2, 0.0);
            for s in &sources {
                let on = if s.is_mic() {
                    shared.mic_on.load(Ordering::Relaxed)
                } else {
                    shared.sys_on.load(Ordering::Relaxed)
                };
                s.tl.lock().unwrap().take_into(
                    self.written,
                    n,
                    &mut self.mix,
                    if on { 1.0 } else { 0.0 },
                );
            }
            self.pcm.clear();
            self.pcm.extend(
                self.mix
                    .iter()
                    .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16),
            );
            unsafe {
                let bytes = (self.pcm.len() * 2) as u32;
                let buf = MFCreateMemoryBuffer(bytes)?;
                let mut p = std::ptr::null_mut();
                buf.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(self.pcm.as_ptr() as *const u8, p, bytes as usize);
                buf.Unlock()?;
                buf.SetCurrentLength(bytes)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&buf)?;
                let t0 = (self.written as i128 * 10_000_000 / RATE as i128) as i64;
                let t1 = ((self.written + n as u64) as i128 * 10_000_000 / RATE as i128) as i64;
                s.SetSampleTime(t0)?;
                s.SetSampleDuration(t1 - t0)?;
                w.WriteSample(stream, &s)?;
            }
            self.written += n as u64;
        }
        Ok(())
    }
}

/// Active capture endpoints as (id, friendly name), for the settings page.
#[allow(dead_code)]
pub fn list_mics() -> Vec<(String, String)> {
    let mut v = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en) = enumerator() else { return v };
        let Ok(col) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else {
            return v;
        };
        let n = col.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(d) = col.Item(i) else { continue };
            let id = match d.GetId() {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    s
                }
                Err(_) => continue,
            };
            let name = d
                .OpenPropertyStore(STGM_READ)
                .and_then(|ps| ps.GetValue(&PKEY_Device_FriendlyName))
                .and_then(|pv| {
                    let p: PWSTR = PropVariantToStringAlloc(&pv)?;
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                    Ok(s)
                })
                .unwrap_or_else(|_| id.clone());
            v.push((id, name));
        }
    }
    v
}
