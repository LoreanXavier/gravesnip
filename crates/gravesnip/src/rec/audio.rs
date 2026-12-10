//! Audio for recordings: WASAPI loopback of the default render device and
//! WASAPI capture of a microphone, each converted to 48 kHz stereo float and
//! placed on the media timeline by its QPC packet time. The engine thread
//! mixes the timelines, pads silence where a source had nothing (loopback
//! sends no packets while nothing plays), and writes 16 bit PCM to the AAC
//! encoder stream.

use super::engine::{Result, Shared};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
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
    /// Frame spans `[a, b)` of `data` that are padding for a gap between
    /// packets, not captured audio.
    filled: VecDeque<(u64, u64)>,
}

impl Timeline {
    fn end(&self) -> u64 {
        self.front + (self.data.len() / 2) as u64
    }

    fn push_at(&mut self, pos: u64, frames: &[f32]) {
        let mut frames = frames;
        // The first packet of a source that starts late (unmuted, switched
        // or retried mid-recording) begins the timeline where it lands:
        // padding from frame 0 would allocate the whole recording so far.
        // Once the mixer has taken from the timeline, `front` is past 0.
        if self.front == 0 && self.data.is_empty() {
            self.front = pos;
        }
        let end = self.end();
        if pos > end + TOLERANCE {
            let gap = (pos - end) as usize;
            self.data.extend(std::iter::repeat_n(0.0, gap * 2));
            self.filled.push_back((end, pos));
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
    /// Returns how many of them were captured audio (gap padding does not
    /// count).
    fn take_into(&mut self, start: u64, n: usize, out: &mut [f32], gain: f32) -> usize {
        let end = self.end();
        let mut had = 0;
        for i in 0..n {
            let idx = start + i as u64;
            if idx >= self.front && idx < end {
                let o = ((idx - self.front) * 2) as usize;
                out[i * 2] += self.data[o] * gain;
                out[i * 2 + 1] += self.data[o + 1] * gain;
                had += 1;
            }
        }
        let upto = start + n as u64;
        let (lo, hi) = (start.max(self.front), upto.min(end));
        for &(a, b) in &self.filled {
            let (a, b) = (a.max(lo), b.min(hi));
            if b > a {
                had -= (b - a) as usize;
            }
        }
        while self.filled.front().is_some_and(|f| f.1 <= upto) {
            self.filled.pop_front();
        }
        if upto > self.front {
            let k = ((upto - self.front) as usize).min(self.data.len() / 2);
            self.data.drain(..k * 2);
            self.front += k as u64;
            if self.data.is_empty() {
                self.front = self.front.max(upto);
            }
        }
        had
    }
}

pub(crate) struct Source {
    kind: SourceKind,
    tl: Mutex<Timeline>,
    alive: AtomicBool,
    quit: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    diag: Mutex<Diag>,
    /// 48 kHz frames placed on the timeline.
    frames: AtomicU64,
    /// Largest absolute sample placed on the timeline, as f32 bits.
    peak: AtomicU32,
    /// 48 kHz frames the mixer took from this source with its toggle on.
    mixed: AtomicU64,
}

#[derive(Default, Clone)]
struct Diag {
    device: String,
    format: String,
    started: bool,
    error: Option<(String, String)>,
    /// Initialize attempts that failed: "<format>: <HRESULT>".
    attempts: Vec<String>,
}

/// What one audio source did during a recording, for `recording_saved`
/// and the `--test-record` report.
#[derive(Debug, Clone, Default)]
pub struct SourceReport {
    pub mic: bool,
    pub device: String,
    pub format: String,
    pub started: bool,
    /// (HRESULT, message) of the failure that ended the source.
    pub error: Option<(String, String)>,
    pub attempts: Vec<String>,
    pub frames: u64,
    pub peak: f32,
    pub mixed_frames: u64,
}

impl Source {
    pub(crate) fn spawn(kind: SourceKind, shared: Arc<Shared>) -> Arc<Source> {
        let s = Arc::new(Source {
            kind,
            tl: Mutex::new(Timeline::default()),
            alive: AtomicBool::new(true),
            quit: AtomicBool::new(false),
            thread: Mutex::new(None),
            diag: Mutex::new(Diag::default()),
            frames: AtomicU64::new(0),
            peak: AtomicU32::new(0),
            mixed: AtomicU64::new(0),
        });
        let s2 = s.clone();
        let h = std::thread::Builder::new()
            .name("rec-audio".into())
            .spawn(move || {
                let r = unsafe { capture_loop(&s2, &shared) };
                if let Err(e) = r {
                    let hr = format!("0x{:08X}", e.code().0 as u32);
                    let msg = e.message().to_string();
                    let d = {
                        let mut d = s2.diag.lock().unwrap();
                        d.error = Some((hr.clone(), msg.clone()));
                        d.clone()
                    };
                    crate::metrics::record(
                        "recording_audio_source",
                        serde_json::json!({
                            "source": s2.label(),
                            "state": if d.started { "error" } else { "fail" },
                            "device": d.device,
                            "format": d.format,
                            "hresult": hr,
                            "error": msg,
                            "attempts": d.attempts,
                        }),
                    );
                }
                s2.alive.store(false, Ordering::SeqCst);
            });
        *s.thread.lock().unwrap() = h.ok();
        s
    }
    fn label(&self) -> &'static str {
        if self.is_mic() {
            "mic"
        } else {
            "system"
        }
    }
    pub(crate) fn is_mic(&self) -> bool {
        matches!(self.kind, SourceKind::Mic(_))
    }
    pub(crate) fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
    /// Ended, and the mixer has taken everything it captured.
    pub(crate) fn drained(&self) -> bool {
        !self.alive() && self.tl.lock().unwrap().data.is_empty()
    }
    pub(crate) fn stop(&self) {
        self.quit.store(true, Ordering::SeqCst);
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }
    /// True once the timeline holds audio up to 48 kHz frame `pos`.
    pub(crate) fn covers(&self, pos: u64) -> bool {
        self.tl.lock().unwrap().end() >= pos
    }
    pub(crate) fn report(&self) -> SourceReport {
        let d = self.diag.lock().unwrap().clone();
        SourceReport {
            mic: self.is_mic(),
            device: d.device,
            format: d.format,
            started: d.started,
            error: d.error,
            attempts: d.attempts,
            frames: self.frames.load(Ordering::Relaxed),
            peak: f32::from_bits(self.peak.load(Ordering::Relaxed)),
            mixed_frames: self.mixed.load(Ordering::Relaxed),
        }
    }
    /// Converts one packet in the device format, resamples it and places
    /// it on the timeline at its QPC time. Shared by WASAPI and the test
    /// sine so both take the same path to the mixer.
    #[allow(clippy::too_many_arguments)]
    unsafe fn deliver(
        &self,
        shared: &Shared,
        fmt: &Format,
        rs: &mut Resampler,
        data: *const u8,
        frames: usize,
        silent: bool,
        qpc: i64,
        tmp: &mut Vec<f32>,
        out: &mut Vec<f32>,
    ) {
        tmp.clear();
        if silent || data.is_null() {
            tmp.resize(frames * 2, 0.0);
        } else {
            to_stereo(fmt, data, frames, tmp);
        }
        out.clear();
        rs.process(tmp, out);
        if out.is_empty() {
            return;
        }
        if let Some(t) = shared.clock.media_at(qpc) {
            if t >= 0 {
                let pos = (t as i128 * RATE as i128 / 10_000_000) as u64;
                self.tl.lock().unwrap().push_at(pos, out);
                self.frames
                    .fetch_add((out.len() / 2) as u64, Ordering::Relaxed);
                let pk = out.iter().fold(0f32, |m, v| m.max(v.abs()));
                self.peak.fetch_max(pk.to_bits(), Ordering::Relaxed);
            }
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

impl Format {
    fn describe(&self) -> String {
        format!(
            "{}ch {} Hz {}-bit {}",
            self.channels,
            self.rate,
            self.bits,
            if self.float { "float" } else { "int" }
        )
    }
}

unsafe fn friendly_name(d: &IMMDevice) -> Option<String> {
    let ps = d.OpenPropertyStore(STGM_READ).ok()?;
    let pv = ps.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let p: PWSTR = PropVariantToStringAlloc(&pv).ok()?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as _));
    Some(s)
}

impl Source {
    fn started(&self, device: &str, format: String) {
        {
            let mut d = self.diag.lock().unwrap();
            d.device = device.to_string();
            d.format = format.clone();
            d.started = true;
        }
        let ev = serde_json::json!({
            "source": self.label(),
            "state": "start",
            "device": device,
            "format": format,
            "attempts": self.diag.lock().unwrap().attempts.clone(),
        });
        // Not on this thread: capture starts right after, and a slow disk
        // (a virus scan of the metrics file) must not delay it.
        std::thread::spawn(move || crate::metrics::record("recording_audio_source", ev));
    }
    fn attempt_failed(&self, what: String, e: &windows::core::Error) {
        self.diag
            .lock()
            .unwrap()
            .attempts
            .push(format!("{what}: 0x{:08X}", e.code().0 as u32));
    }
    fn set_device(&self, device: &str, format: String) {
        let mut d = self.diag.lock().unwrap();
        d.device = device.to_string();
        d.format = format;
    }
}

unsafe fn capture_loop(src: &Source, shared: &Shared) -> Result<()> {
    if src.is_mic() {
        if let Some(t) = test_sine() {
            return sine_loop(src, shared, t);
        }
    }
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
    let name = friendly_name(&device).unwrap_or_default();
    src.set_device(&name, String::new());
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
                               // Test hook: GRAVESNIP_TEST_NO_AUTOCONVERT skips the converted request,
                               // as on a device that rejects it, so the mix format path runs.
    let r = if std::env::var_os("GRAVESNIP_TEST_NO_AUTOCONVERT").is_some() {
        Err(windows::core::Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT))
    } else {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            base | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            buffer,
            0,
            &want,
            None,
        )
    };
    if let Err(e) = &r {
        src.attempt_failed(format!("{} autoconvert", parse_format(&want).describe()), e);
    }
    if r.is_ok() {
        let fmt = parse_format(&want);
        src.started(&name, format!("{} (autoconvert)", fmt.describe()));
        return run_client(src, shared, client, fmt);
    }
    // The device's own shared-mode format; to_stereo and the resampler
    // take any channel count, rate and 8/16/24/32-bit or float sample.
    // There is no third step: in shared mode IsFormatSupported's closest
    // match is the mix format (measured: 1ch 48 kHz float on a USB
    // headset), so it would retry what just failed.
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let mix = client.GetMixFormat()?;
    let f = parse_format(mix);
    let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, base, buffer, 0, mix, None);
    CoTaskMemFree(Some(mix as _));
    match r {
        Ok(()) => {
            src.started(&name, format!("{} (mix format)", f.describe()));
            run_client(src, shared, client, f)
        }
        Err(e) => {
            src.attempt_failed(format!("{} mix format", f.describe()), &e);
            Err(e)
        }
    }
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
    // Runs until the recording has written its last audio (Source::stop),
    // not just until the engine stops: packets for the final 100 ms or so
    // are still on their way then.
    while !src.quit.load(Ordering::SeqCst) {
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
            // Converted before the buffer goes back to WASAPI.
            src.deliver(
                shared,
                &fmt,
                &mut rs,
                data,
                frames as usize,
                flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0,
                qpc as i64,
                &mut tmp,
                &mut out,
            );
            cap.ReleaseBuffer(frames)?;
        }
    }
    let _ = client.Stop();
    Ok(())
}

/// Test hook `GRAVESNIP_TEST_MIC_SINE=<hz>[,<channels>x<rate>x<bits>[f]]`:
/// the mic source plays a 0.5 amplitude sine in the given device format
/// (default mono 44.1 kHz 16-bit) instead of opening a capture device,
/// through the same conversion, timeline, mixer and writer as a real mic.
pub(crate) struct TestSine {
    hz: f32,
    fmt: Format,
}

fn test_sine() -> Option<TestSine> {
    let v = std::env::var("GRAVESNIP_TEST_MIC_SINE").ok()?;
    let (hz, f) = v.split_once(',').unwrap_or((&v, "1x44100x16"));
    let hz: f32 = hz.trim().parse().ok()?;
    let float = f.ends_with('f');
    let mut it = f.trim_end_matches('f').split('x');
    let channels: usize = it.next()?.parse().ok()?;
    let rate: u32 = it.next()?.parse().ok()?;
    let bits: u16 = it.next()?.parse().ok()?;
    Some(TestSine {
        hz,
        fmt: Format {
            channels,
            rate,
            bits,
            float,
            block: channels * (bits / 8) as usize,
        },
    })
}

fn encode_sample(fmt: &Format, v: f32, out: &mut Vec<u8>) {
    match (fmt.float, fmt.bits) {
        (true, 32) => out.extend_from_slice(&v.to_le_bytes()),
        (false, 16) => out.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
        (false, 24) => out.extend_from_slice(&((v * 8_388_607.0) as i32).to_le_bytes()[..3]),
        (false, 32) => out.extend_from_slice(&((v as f64 * 2_147_483_647.0) as i32).to_le_bytes()),
        _ => out.extend(std::iter::repeat_n(0u8, (fmt.bits / 8) as usize)),
    }
}

unsafe fn sine_loop(src: &Source, shared: &Shared, t: TestSine) -> Result<()> {
    let fmt = t.fmt;
    src.started("test sine", format!("{} (test sine)", fmt.describe()));
    let mut rs = Resampler::new(fmt.rate);
    let (mut tmp, mut out, mut bytes) = (Vec::new(), Vec::new(), Vec::new());
    let t0 = super::engine::now_hns();
    let mut made: u64 = 0;
    let mut phase = 0f32;
    while !src.quit.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
        // Like a device: whole 10 ms packets, stamped with the QPC time of
        // their first frame.
        let packet = (fmt.rate / 100) as u64;
        let due = ((super::engine::now_hns() - t0) as u64 * fmt.rate as u64 / 10_000_000) / packet
            * packet;
        while made < due {
            bytes.clear();
            for _ in 0..packet {
                let v = (phase * std::f32::consts::TAU).sin() * 0.5;
                phase = (phase + t.hz / fmt.rate as f32).fract();
                for _ in 0..fmt.channels {
                    encode_sample(&fmt, v, &mut bytes);
                }
            }
            let qpc = t0 + (made as i128 * 10_000_000 / fmt.rate as i128) as i64;
            src.deliver(
                shared,
                &fmt,
                &mut rs,
                bytes.as_ptr(),
                packet as usize,
                false,
                qpc,
                &mut tmp,
                &mut out,
            );
            made += packet;
        }
    }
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
                let had = s.tl.lock().unwrap().take_into(
                    self.written,
                    n,
                    &mut self.mix,
                    if on { 1.0 } else { 0.0 },
                );
                if on {
                    s.mixed.fetch_add(had as u64, Ordering::Relaxed);
                }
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

/// An active capture endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    /// Endpoint id exactly as MMDevice reports it. `GetDevice` takes other
    /// spellings too (the GUIDs upper case, as Device Manager shows them),
    /// but such a device then fails `Initialize` with 0x887C001A on some
    /// endpoints, so ids are always taken from this list.
    pub id: String,
    pub name: String,
    /// The default capture device (console role), what "" records from.
    pub default: bool,
}

/// Bumped by the endpoint watcher whenever a device is added, removed,
/// enabled or disabled, or the default capture device changes.
static MIC_GEN: AtomicU64 = AtomicU64::new(0);
/// The watcher is registered with MMDevice.
static WATCHING: AtomicBool = AtomicBool::new(false);

#[windows_core::implement(IMMNotificationClient)]
struct DeviceWatch;

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(
        &self,
        _id: &windows_core::PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows_core::Result<()> {
        MIC_GEN.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &windows_core::PCWSTR) -> windows_core::Result<()> {
        MIC_GEN.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &windows_core::PCWSTR) -> windows_core::Result<()> {
        MIC_GEN.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &windows_core::PCWSTR,
    ) -> windows_core::Result<()> {
        if flow == eCapture && role == eConsole {
            MIC_GEN.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &windows_core::PCWSTR,
        _key: &windows::Win32::Foundation::PROPERTYKEY,
    ) -> windows_core::Result<()> {
        Ok(())
    }
}

/// A number that changes when the capture devices may have changed, like
/// the original's device watchers: callers re-list when it moves. The
/// watcher is registered on first use, on its own MTA thread that lives
/// as long as the process.
///
/// Test hook: with `GRAVESNIP_TEST_MICS_FILE` it is the file's content.
pub fn mic_generation() -> u64 {
    if let Some(v) = test_mics_file() {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        v.hash(&mut h);
        return h.finish();
    }
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("mic-watch".into())
            .spawn(|| unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let Ok(en) = enumerator() else { return };
                let client: IMMNotificationClient = DeviceWatch.into();
                if en.RegisterEndpointNotificationCallback(&client).is_err() {
                    return;
                }
                WATCHING.store(true, Ordering::SeqCst);
                // Registered for the life of the process; this thread keeps
                // the apartment the enumerator lives in.
                loop {
                    std::thread::park();
                }
            });
    });
    MIC_GEN.load(Ordering::SeqCst)
}

/// `GRAVESNIP_TEST_MICS_FILE=<path>`: the fake device list, re-read on
/// every call so a test can plug and unplug devices mid-run.
fn test_mics_file() -> Option<String> {
    let p = std::env::var_os("GRAVESNIP_TEST_MICS_FILE")?;
    Some(std::fs::read_to_string(p).unwrap_or_default())
}

/// Active capture endpoints, the default device first, then in the order
/// Windows lists them.
///
/// Test hooks: `GRAVESNIP_TEST_MICS=<id>=<name>;<id>=<name>...` replaces the
/// list (the first entry is the default); an empty value means no mic.
/// `GRAVESNIP_TEST_MICS_FILE` holds the same in a file.
pub fn list_mics() -> Vec<Mic> {
    if let Some(v) = test_mics_file().or_else(|| std::env::var("GRAVESNIP_TEST_MICS").ok()) {
        let v = v.trim();
        return v
            .split(';')
            .filter(|e| !e.is_empty())
            .enumerate()
            .map(|(i, e)| {
                let (id, name) = e.split_once('=').unwrap_or((e, e));
                Mic {
                    id: id.to_string(),
                    name: name.to_string(),
                    default: i == 0,
                }
            })
            .collect();
    }
    let mut v = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en) = enumerator() else { return v };
        let default = en
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .ok()
            .and_then(|d| endpoint_id(&d));
        let Ok(col) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else {
            return v;
        };
        let n = col.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(d) = col.Item(i) else { continue };
            let Some(id) = endpoint_id(&d) else { continue };
            let name = friendly_name(&d).unwrap_or_else(|| id.clone());
            let default = default.as_deref() == Some(id.as_str());
            v.push(Mic { id, name, default });
        }
    }
    // Stable: the default first, the rest as listed.
    v.sort_by_key(|m| !m.default);
    v
}

unsafe fn endpoint_id(d: &IMMDevice) -> Option<String> {
    let p = d.GetId().ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    s
}

/// The mic a recording should open: the saved choice while it is plugged
/// in, else the default device. None when there is no mic at all.
pub fn resolve_mic<'a>(saved: Option<&str>, mics: &'a [Mic]) -> Option<&'a Mic> {
    saved
        .and_then(|id| mics.iter().find(|m| m.id.eq_ignore_ascii_case(id)))
        .or_else(|| mics.iter().find(|m| m.default))
        .or_else(|| mics.first())
}

/// The `SourceKind::Mic` id for a saved choice: the endpoint's own id
/// spelling while it is present, "" (the default device) otherwise.
pub fn mic_source_id(saved: Option<&str>) -> String {
    mic_source_id_in(saved, &list_mics())
}

/// `mic_source_id` against a list already read.
pub fn mic_source_id_in(saved: Option<&str>, mics: &[Mic]) -> String {
    match resolve_mic(saved, mics) {
        Some(m) if !m.default => m.id.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(channels: usize, rate: u32, bits: u16, float: bool) -> Format {
        Format {
            channels,
            rate,
            bits,
            float,
            block: channels * (bits / 8) as usize,
        }
    }

    fn convert(f: &Format, v: &[f32]) -> Vec<f32> {
        let mut bytes = Vec::new();
        for &x in v {
            for _ in 0..f.channels {
                encode_sample(f, x, &mut bytes);
            }
        }
        let mut out = Vec::new();
        to_stereo(f, bytes.as_ptr(), v.len(), &mut out);
        out
    }

    #[test]
    fn mono_and_packed_formats_reach_both_channels() {
        let v = [0.5f32, -0.25, 0.0, 0.75];
        for f in [
            fmt(1, 48000, 16, false),
            fmt(1, 44100, 24, false),
            fmt(1, 48000, 32, false),
            fmt(1, 48000, 32, true),
            fmt(2, 44100, 16, false),
            fmt(2, 48000, 24, false),
        ] {
            let out = convert(&f, &v);
            assert_eq!(out.len(), v.len() * 2, "{}", f.describe());
            for (i, x) in v.iter().enumerate() {
                assert!((out[i * 2] - x).abs() < 1e-3, "{} L{i}", f.describe());
                assert!((out[i * 2 + 1] - x).abs() < 1e-3, "{} R{i}", f.describe());
            }
        }
    }

    #[test]
    fn resampler_keeps_length_and_pitch() {
        // 1 s of 440 Hz at 44.1 kHz, fed in 10 ms packets.
        let mut rs = Resampler::new(44100);
        let mut out = Vec::new();
        let mut phase = 0f32;
        for _ in 0..100 {
            let mut p = Vec::new();
            for _ in 0..441 {
                let v = (phase * std::f32::consts::TAU).sin() * 0.5;
                phase = (phase + 440.0 / 44100.0).fract();
                p.push(v);
                p.push(v);
            }
            rs.process(&p, &mut out);
        }
        let frames = out.len() / 2;
        assert!((47990..=48000).contains(&frames), "{frames}");
        let mut up = 0;
        for i in 1..frames {
            if out[(i - 1) * 2] < 0.0 && out[i * 2] >= 0.0 {
                up += 1;
            }
        }
        assert!((439..=441).contains(&up), "{up}");
    }

    fn mics() -> Vec<Mic> {
        ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(i, n)| Mic {
                id: format!("{{0.0.1.00000000}}.{{{n}}}"),
                name: n.to_uppercase(),
                default: i == 1,
            })
            .collect()
    }

    #[test]
    fn saved_mic_is_used_while_present_else_the_default() {
        let m = mics();
        assert_eq!(resolve_mic(None, &m).unwrap().name, "B");
        assert_eq!(
            resolve_mic(Some("{0.0.1.00000000}.{c}"), &m).unwrap().name,
            "C"
        );
        // GUID case differs from the endpoint's own spelling.
        assert_eq!(
            resolve_mic(Some("{0.0.1.00000000}.{C}"), &m).unwrap().id,
            "{0.0.1.00000000}.{c}"
        );
        // Unplugged: back to the default.
        assert_eq!(
            resolve_mic(Some("{0.0.1.00000000}.{gone}"), &m)
                .unwrap()
                .name,
            "B"
        );
        assert!(resolve_mic(Some("x"), &[]).is_none());
    }

    #[test]
    fn timeline_fills_gaps_and_drops_overlap() {
        let mut t = Timeline::default();
        t.push_at(0, &[1.0; 960 * 2]);
        // A late packet 100 ms on: silence in between.
        t.push_at(5760, &[0.5; 480 * 2]);
        assert_eq!(t.end(), 5760 + 480);
        // An early duplicate is cut to what is new.
        t.push_at(0, &[0.25; 7000 * 2]);
        assert_eq!(t.end(), 7000);
        let mut out = vec![0.0; 7000 * 2];
        let had = t.take_into(0, 7000, &mut out, 1.0);
        assert_eq!(out[0], 1.0);
        assert_eq!(out[2000 * 2], 0.0);
        assert_eq!(out[5760 * 2], 0.5);
        assert_eq!(out[6500 * 2], 0.25);
        // The 100 ms of padding is not captured audio.
        assert_eq!(had, 7000 - (5760 - 960));
    }

    #[test]
    fn timeline_padding_is_not_counted_across_takes() {
        let mut t = Timeline::default();
        t.push_at(0, &[1.0; 960 * 2]);
        t.push_at(4800, &[1.0; 960 * 2]);
        let mut out = vec![0.0; 2880 * 2];
        // [0, 2880): 960 captured, the rest padding.
        assert_eq!(t.take_into(0, 2880, &mut out, 1.0), 960);
        // [2880, 5760): padding to 4800, then 960 captured.
        assert_eq!(t.take_into(2880, 2880, &mut out, 1.0), 960);
        assert!(t.filled.is_empty());
    }

    #[test]
    fn device_watch_registers() {
        if std::env::var_os("GRAVESNIP_TEST_MICS_FILE").is_some() {
            return;
        }
        mic_generation();
        let t = std::time::Instant::now();
        while !WATCHING.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(WATCHING.load(Ordering::SeqCst));
    }

    #[test]
    fn late_first_packet_does_not_pad_from_zero() {
        // A mic opened 30 minutes into a recording.
        let at = 48000 * 60 * 30;
        let mut t = Timeline::default();
        t.push_at(at, &[0.5; 480 * 2]);
        assert_eq!(t.data.len(), 480 * 2);
        assert_eq!(t.end(), at + 480);
        let mut out = vec![0.0; 960 * 2];
        assert_eq!(t.take_into(at - 480, 960, &mut out, 1.0), 480);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[480 * 2], 0.5);
        // Once the mixer has used it, a later gap is padded as before.
        t.push_at(at + 960 + 4800, &[0.5; 480 * 2]);
        assert_eq!(t.end(), at + 960 + 4800 + 480);
    }
}
