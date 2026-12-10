//! Recording engine: Windows.Graphics.Capture of one monitor, cropped and
//! scaled on the GPU by the D3D11 video processor into NV12, fed as D3D11
//! textures to an MP4 sink writer with a hardware encoder. Audio comes from
//! `audio.rs` and is written by the same thread so both streams share one
//! clock.
//!
//! Timing model: a single media clock in 100 ns units derived from QPC that
//! stops while paused. Video is constant frame rate: tick `k` is due at
//! `k * 1e7 / fps` media time and carries whatever frame the capture side
//! delivered last (a duplicate when the desktop is static, newer frames
//! replace older ones when they arrive faster than the tick). Audio sample
//! positions come from the same clock, so pause leaves no gap in either.

use super::audio::{self, Mixer, SourceKind};
use gravesnip_core::geometry::Rect;
use gravesnip_core::recording::{Codec, EncoderConfig};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

pub type Result<T> = windows::core::Result<T>;

pub(crate) fn err(msg: &str) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, msg)
}

/// QPC in 100 ns units, the same unit WASAPI reports packet times in.
pub(crate) fn now_hns() -> i64 {
    let (mut q, mut f) = (0i64, 0i64);
    unsafe {
        let _ = QueryPerformanceCounter(&mut q);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (q as i128 * 10_000_000 / f.max(1) as i128) as i64
}

struct ClockState {
    start: i64,
    paused_total: i64,
    pause_start: Option<i64>,
}

/// Media time: QPC time since start minus time spent paused.
pub(crate) struct Clock {
    st: Mutex<ClockState>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            st: Mutex::new(ClockState {
                start: now_hns(),
                paused_total: 0,
                pause_start: None,
            }),
        }
    }
    fn restart(&self) {
        let mut s = self.st.lock().unwrap();
        *s = ClockState {
            start: now_hns(),
            paused_total: 0,
            pause_start: None,
        };
    }
    pub(crate) fn media_now(&self) -> i64 {
        let s = self.st.lock().unwrap();
        s.pause_start.unwrap_or_else(now_hns) - s.start - s.paused_total
    }
    /// Media time of a QPC instant, or None while paused.
    pub(crate) fn media_at(&self, hns: i64) -> Option<i64> {
        let s = self.st.lock().unwrap();
        if s.pause_start.is_some() {
            return None;
        }
        Some(hns - s.start - s.paused_total)
    }
    pub(crate) fn paused(&self) -> bool {
        self.st.lock().unwrap().pause_start.is_some()
    }
    fn pause(&self) {
        let mut s = self.st.lock().unwrap();
        if s.pause_start.is_none() {
            s.pause_start = Some(now_hns());
        }
    }
    fn resume(&self) {
        let mut s = self.st.lock().unwrap();
        if let Some(p) = s.pause_start.take() {
            s.paused_total += now_hns() - p;
        }
    }
}

/// State shared by the UI thread, the engine thread and the audio threads.
pub(crate) struct Shared {
    pub clock: Clock,
    pub stop: AtomicBool,
    pub discard: AtomicBool,
    pub mic_on: AtomicBool,
    pub sys_on: AtomicBool,
    /// Frames written to the encoder.
    pub frames: AtomicU64,
    /// Ticks that carried a new capture frame.
    pub unique: AtomicU64,
    /// Ticks that repeated the previous frame (static desktop or a miss).
    pub duplicated: AtomicU64,
    /// Ticks with no free encoder surface: a gap in the output.
    pub dropped: AtomicU64,
    /// Frames delivered by Windows.Graphics.Capture.
    pub captured: AtomicU64,
    pub sources: Mutex<Vec<Arc<audio::Source>>>,
    /// Ended sources the mixer has emptied (a mic switched away from, or
    /// one that failed), kept for the report.
    pub retired: Mutex<Vec<Arc<audio::Source>>>,
}

/// What the engine ended up using, known once start() returns.
#[derive(Debug, Clone)]
pub struct StartInfo {
    pub codec: Codec,
    pub encoder: String,
    pub hardware: bool,
    pub adapter: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub audio_bitrate_bps: u32,
}

#[derive(Debug, Clone)]
pub struct Stats {
    pub info: StartInfo,
    pub frames: u64,
    pub unique: u64,
    pub duplicated: u64,
    pub dropped: u64,
    pub captured: u64,
    pub audio_frames: u64,
    pub duration: Duration,
    /// One entry per audio source that ran.
    pub sources: Vec<audio::SourceReport>,
}

// Parts of the public API (info, toggles' state, counters, plain stop) are
// for the settings page and the lead's wiring and have no caller yet.
#[allow(dead_code)]
pub struct Recording {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<Result<Stats>>>,
    out: PathBuf,
    /// Mic endpoint id ("" = default device), used whenever the mic is on.
    mic: String,
    pub info: StartInfo,
}

struct Params {
    region: Rect,
    monitor: crate::capture::Monitor,
    cfg: EncoderConfig,
    show_cursor: bool,
    out: PathBuf,
}

impl Recording {
    /// Starts recording `region` (virtual-desktop physical pixels) of
    /// `monitor`. Returns once the encoder is running and the first frame
    /// has arrived. `mic`: on or off, and the endpoint id to record from
    /// ("" is the default capture device).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        region: Rect,
        monitor: crate::capture::Monitor,
        cfg: EncoderConfig,
        mic_on: bool,
        mic: String,
        system_audio: bool,
        show_cursor: bool,
        out: PathBuf,
    ) -> Result<Recording> {
        let shared = Arc::new(Shared {
            clock: Clock::new(),
            stop: AtomicBool::new(false),
            discard: AtomicBool::new(false),
            mic_on: AtomicBool::new(mic_on),
            sys_on: AtomicBool::new(system_audio),
            frames: AtomicU64::new(0),
            unique: AtomicU64::new(0),
            duplicated: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            captured: AtomicU64::new(0),
            sources: Mutex::new(Vec::new()),
            retired: Mutex::new(Vec::new()),
        });
        if let Some(d) = out.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let (tx, rx) = mpsc::sync_channel::<Result<StartInfo>>(1);
        let p = Params {
            region,
            monitor,
            cfg,
            show_cursor,
            out: out.clone(),
        };
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("rec-video".into())
            .spawn(move || run(p, sh, tx))
            .map_err(|_| err("spawn"))?;
        let info = match rx.recv() {
            Ok(Ok(i)) => i,
            Ok(Err(e)) => {
                let _ = thread.join();
                let _ = std::fs::remove_file(&out);
                return Err(e);
            }
            Err(_) => {
                let r = thread.join();
                let _ = std::fs::remove_file(&out);
                return Err(match r {
                    Ok(Err(e)) => e,
                    _ => err("engine thread ended"),
                });
            }
        };
        let rec = Recording {
            shared,
            thread: Some(thread),
            out,
            mic: mic.clone(),
            info,
        };
        if system_audio {
            rec.ensure_source(SourceKind::System);
        }
        if mic_on {
            rec.ensure_source(SourceKind::Mic(mic));
        }
        Ok(rec)
    }

    fn ensure_source(&self, kind: SourceKind) {
        let mut v = self.shared.sources.lock().unwrap();
        let is_mic = matches!(kind, SourceKind::Mic(_));
        if v.iter().any(|s| s.is_mic() == is_mic && s.alive()) {
            return;
        }
        // Ended sources the mixer has emptied leave the mix; they stay for
        // the report.
        let (done, keep): (Vec<_>, Vec<_>) = v.drain(..).partition(|s| s.drained());
        *v = keep;
        self.shared.retired.lock().unwrap().extend(done);
        v.push(audio::Source::spawn(kind, self.shared.clone()));
    }

    pub fn pause(&self) {
        self.shared.clock.pause();
    }
    pub fn resume(&self) {
        self.shared.clock.resume();
    }
    pub fn is_paused(&self) -> bool {
        self.shared.clock.paused()
    }
    /// Recorded time so far, without pauses.
    pub fn elapsed(&self) -> Duration {
        Duration::from_nanos(self.shared.clock.media_now().max(0) as u64 * 100)
    }
    #[allow(dead_code)]
    pub fn mic_on(&self) -> bool {
        self.shared.mic_on.load(Ordering::Relaxed)
    }
    #[allow(dead_code)]
    pub fn system_audio_on(&self) -> bool {
        self.shared.sys_on.load(Ordering::Relaxed)
    }
    /// Mutes or unmutes the mic. The device is opened on first use only, so
    /// the privacy indicator does not show while the mic is off.
    pub fn set_mic(&self, on: bool) {
        self.shared.mic_on.store(on, Ordering::Relaxed);
        if on {
            self.ensure_source(SourceKind::Mic(self.mic.clone()));
        }
    }
    /// Records from another mic from now on ("" = default device). The old
    /// device is closed; while the mic is muted the new one opens on unmute.
    /// The same device again reopens it if it is on but not running (it
    /// failed, or was unplugged and is back).
    pub fn set_mic_device(&mut self, id: String) {
        if self.mic != id {
            self.mic = id;
            // The old device stops capturing but its source stays in the
            // mix: the mixer runs LAG_HNS behind and still has to take the
            // last audio it captured.
            let old: Vec<Arc<audio::Source>> = self
                .shared
                .sources
                .lock()
                .unwrap()
                .iter()
                .filter(|s| s.is_mic() && s.alive())
                .cloned()
                .collect();
            // Outside the lock: stop joins the capture thread, and the
            // mixer takes the lock every video frame.
            for s in old {
                s.stop();
            }
        }
        if self.mic_on() {
            self.ensure_source(SourceKind::Mic(self.mic.clone()));
        }
    }
    /// Mute state and device together, as the bar shows them (applied once
    /// the recording has started, for choices made while it was starting).
    /// Mute first, so a muted pick does not open the new device and an
    /// unmute does not open the old one.
    pub fn set_mic_state(&mut self, on: bool, id: String) {
        self.shared.mic_on.store(on, Ordering::Relaxed);
        self.set_mic_device(id);
    }
    /// The mic endpoint id in use ("" = default device).
    pub fn mic_device(&self) -> &str {
        &self.mic
    }
    /// The mic is on but no mic source is running: its device could not be
    /// opened or stopped working. A later retry that works clears it.
    pub fn mic_failed(&self) -> bool {
        self.mic_on()
            && !self
                .shared
                .sources
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.is_mic() && s.alive())
    }
    pub fn set_system_audio(&self, on: bool) {
        self.shared.sys_on.store(on, Ordering::Relaxed);
        if on {
            self.ensure_source(SourceKind::System);
        }
    }
    #[allow(dead_code)]
    pub fn counters(&self) -> (u64, u64, u64) {
        (
            self.shared.frames.load(Ordering::Relaxed),
            self.shared.duplicated.load(Ordering::Relaxed),
            self.shared.dropped.load(Ordering::Relaxed),
        )
    }

    fn finish(&mut self) -> Result<Stats> {
        // Resume so the engine sees the stop flag promptly.
        self.shared.clock.resume();
        self.shared.stop.store(true, Ordering::SeqCst);
        let r = match self.thread.take() {
            Some(t) => t
                .join()
                .unwrap_or_else(|_| Err(err("engine thread panicked"))),
            None => Err(err("already stopped")),
        };
        let mut sources = std::mem::take(&mut *self.shared.retired.lock().unwrap());
        sources.extend(std::mem::take(&mut *self.shared.sources.lock().unwrap()));
        let mut reports = Vec::new();
        for s in sources {
            s.stop();
            reports.push(s.report());
        }
        r.map(|mut st| {
            st.sources = reports;
            st
        })
    }

    /// Stops, finalizes the MP4 and returns its path.
    #[allow(dead_code)]
    pub fn stop(self) -> Result<PathBuf> {
        self.stop_with_stats().map(|(p, _)| p)
    }

    pub fn stop_with_stats(mut self) -> Result<(PathBuf, Stats)> {
        let r = self.finish();
        match r {
            Ok(s) => Ok((self.out.clone(), s)),
            Err(e) => {
                let _ = std::fs::remove_file(&self.out);
                Err(e)
            }
        }
    }

    /// Stops and deletes the file.
    pub fn discard(mut self) {
        self.shared.discard.store(true, Ordering::SeqCst);
        let _ = self.finish();
        let _ = std::fs::remove_file(&self.out);
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.shared.discard.store(true, Ordering::SeqCst);
            let _ = self.finish();
            let _ = std::fs::remove_file(&self.out);
        }
    }
}

// ---------------------------------------------------------------------------
// Device and adapter

pub(crate) struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    pub luid: LUID,
    pub name: String,
}

unsafe fn adapter_for_monitor(hmon: isize) -> Option<IDXGIAdapter1> {
    let f: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
    let mut i = 0;
    while let Ok(a) = f.EnumAdapters1(i) {
        i += 1;
        let mut j = 0;
        while let Ok(o) = a.EnumOutputs(j) {
            j += 1;
            if let Ok(d) = o.GetDesc() {
                if d.Monitor.0 as isize == hmon {
                    return Some(a);
                }
            }
        }
    }
    None
}

fn wide(s: &[u16]) -> String {
    let n = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..n])
}

/// D3D11 device on the adapter that drives `hmon` (or the default one),
/// with video support and multithread protection: the capture callback,
/// the engine thread and the encoder all use it.
pub(crate) fn create_gpu(hmon: Option<isize>) -> Result<Gpu> {
    unsafe {
        let adapter = hmon.and_then(|h| adapter_for_monitor(h));
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut dev = None;
        let mut ctx = None;
        let r = match &adapter {
            Some(a) => D3D11CreateDevice(
                a,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            ),
            None => Err(err("no adapter")),
        };
        if r.is_err() {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                Some(&mut ctx),
            )?;
        }
        let device: ID3D11Device = dev.ok_or_else(|| err("no device"))?;
        let ctx = ctx.ok_or_else(|| err("no context"))?;
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let dxgi: IDXGIDevice = device.cast()?;
        let desc = dxgi.GetAdapter()?.GetDesc()?;
        Ok(Gpu {
            device,
            ctx,
            luid: desc.AdapterLuid,
            name: wide(&desc.Description),
        })
    }
}

// ---------------------------------------------------------------------------
// Encoders

pub(crate) fn subtype(c: Codec) -> windows::core::GUID {
    match c {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Hevc => MFVideoFormat_HEVC,
        Codec::Av1 => MFVideoFormat_AV1,
    }
}

pub(crate) unsafe fn attr_string(a: &IMFAttributes, key: &windows::core::GUID) -> Option<String> {
    let mut p = PWSTR::null();
    let mut n = 0u32;
    a.GetAllocatedString(key, &mut p, &mut n).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    s
}

/// One hardware encoder MFT as MFTEnum2 reports it.
#[derive(Debug, Clone)]
pub struct EncoderInfo {
    pub codec: Codec,
    pub name: String,
    /// PCI vendor, e.g. `VEN_10DE` (NVIDIA), `VEN_1002` (AMD).
    pub vendor: String,
}

/// Hardware encoders for `codec`, optionally only those on one adapter.
pub(crate) fn hw_encoders(codec: Codec, luid: Option<LUID>) -> Vec<EncoderInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
        let input = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_NV12,
        };
        let output = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: subtype(codec),
        };
        let mut attrs = None;
        if MFCreateAttributes(&mut attrs, 1).is_err() {
            return out;
        }
        let attrs = attrs.unwrap();
        if let Some(l) = luid {
            let bytes = std::slice::from_raw_parts(
                &l as *const LUID as *const u8,
                std::mem::size_of::<LUID>(),
            );
            let _ = attrs.SetBlob(&MFT_ENUM_ADAPTER_LUID, bytes);
        }
        let mut pp: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        let flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
        if MFTEnum2(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            Some(&input),
            Some(&output),
            &attrs,
            &mut pp,
            &mut n,
        )
        .is_ok()
            && !pp.is_null()
        {
            for i in 0..n as usize {
                let a = std::ptr::read(pp.add(i));
                if let Some(a) = a {
                    let at: IMFAttributes = a.cast().unwrap();
                    let name = attr_string(&at, &MFT_FRIENDLY_NAME_Attribute).unwrap_or_default();
                    let vendor = attr_string(&at, &MFT_ENUM_HARDWARE_VENDOR_ID_Attribute)
                        .unwrap_or_default();
                    out.push(EncoderInfo {
                        codec,
                        name,
                        vendor,
                    });
                }
            }
            CoTaskMemFree(Some(pp as _));
        }
    }
    out
}

/// Every hardware encoder on the machine, for diagnostics.
pub fn encoder_report() -> Vec<EncoderInfo> {
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .flat_map(|c| hw_encoders(c, None))
        .collect()
}

/// Hardware encoders on the adapter that drives the primary monitor (the
/// one recordings normally run on).
pub fn encoders_on_primary_adapter() -> Vec<EncoderInfo> {
    let hmon = crate::capture::monitors()
        .into_iter()
        .find(|m| m.primary)
        .map(|m| m.handle);
    let luid = create_gpu(hmon).ok().map(|g| g.luid);
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .flat_map(|c| hw_encoders(c, luid))
        .collect()
}

/// Codecs with a hardware encoder on the primary monitor's adapter, so the
/// settings page can grey out the rest.
pub fn encoders_available() -> Vec<Codec> {
    let e = encoders_on_primary_adapter();
    [Codec::H264, Codec::Hevc, Codec::Av1]
        .into_iter()
        .filter(|c| e.iter().any(|x| x.codec == *c))
        .collect()
}

/// AAC in Media Foundation takes only these byte rates (96/128/160/192 kbps).
fn aac_bytes_per_sec(bps: u32) -> u32 {
    let opts = [12000u32, 16000, 20000, 24000];
    let want = bps / 8;
    *opts
        .iter()
        .min_by_key(|o| (**o as i64 - want as i64).abs())
        .unwrap()
}

unsafe fn media_type() -> Result<IMFMediaType> {
    MFCreateMediaType()
}

fn pack(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

struct Writer {
    w: IMFSinkWriter,
    encoder: String,
    hardware: bool,
}

unsafe fn video_type(cfg: &EncoderConfig, sub: windows::core::GUID) -> Result<IMFMediaType> {
    let t = media_type()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
    t.SetUINT64(&MF_MT_FRAME_SIZE, pack(cfg.width, cfg.height))?;
    t.SetUINT64(&MF_MT_FRAME_RATE, pack(cfg.fps, 1))?;
    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
    t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    Ok(t)
}

unsafe fn make_writer(
    out: &Path,
    cfg: &EncoderConfig,
    codec: Codec,
    hw: bool,
    mgr: &IMFDXGIDeviceManager,
) -> Result<Writer> {
    let _ = std::fs::remove_file(out);
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 6)?;
    let attrs = attrs.unwrap();
    attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hw as u32)?;
    attrs.SetUnknown(&MF_SINK_WRITER_D3D_MANAGER, mgr)?;
    attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
    attrs.SetUINT32(&MF_LOW_LATENCY, 0)?;
    let w = MFCreateSinkWriterFromURL(
        &HSTRING::from(out.as_os_str()),
        None::<&IMFByteStream>,
        &attrs,
    )?;

    let vout = video_type(cfg, subtype(codec))?;
    vout.SetUINT32(&MF_MT_AVG_BITRATE, cfg.bitrate_bps)?;
    match codec {
        Codec::H264 => vout.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?,
        Codec::Hevc => {
            vout.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH265VProfile_Main_420_8.0 as u32)?
        }
        Codec::Av1 => {}
    }
    let vs = w.AddStream(&vout)?;
    let vin = video_type(cfg, MFVideoFormat_NV12)?;
    let mut enc = None;
    MFCreateAttributes(&mut enc, 4)?;
    let enc = enc.unwrap();
    enc.SetUINT32(
        &CODECAPI_AVEncCommonRateControlMode,
        eAVEncCommonRateControlMode_UnconstrainedVBR.0 as u32,
    )?;
    enc.SetUINT32(&CODECAPI_AVEncCommonMeanBitRate, cfg.bitrate_bps)?;
    enc.SetUINT32(&CODECAPI_AVEncMPVGOPSize, cfg.fps * 2)?;
    enc.SetUINT32(&CODECAPI_AVLowLatencyMode, 0)?;
    if w.SetInputMediaType(vs, &vin, &enc).is_err() {
        // Some encoders reject parameters they do not know; the bitrate
        // on the output type still applies.
        w.SetInputMediaType(vs, &vin, None)?;
    }

    let aout = media_type()?;
    aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
    aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio::RATE)?;
    aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    aout.SetUINT32(
        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
        aac_bytes_per_sec(cfg.audio_bitrate_bps),
    )?;
    let as_ = w.AddStream(&aout)?;
    let ain = media_type()?;
    ain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    ain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    ain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    ain.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio::RATE)?;
    ain.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    ain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
    ain.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, audio::RATE * 4)?;
    w.SetInputMediaType(as_, &ain, None)?;
    w.BeginWriting()?;

    // Which encoder did the sink writer actually load?
    let (mut encoder, mut hardware) = (String::from("unknown"), false);
    if let Ok(ex) = w.cast::<IMFSinkWriterEx>() {
        let mut i = 0;
        loop {
            let mut cat = windows::core::GUID::zeroed();
            let mut t = None;
            if ex
                .GetTransformForStream(vs, i, Some(&mut cat), &mut t)
                .is_err()
            {
                break;
            }
            i += 1;
            if cat != MFT_CATEGORY_VIDEO_ENCODER {
                continue;
            }
            if let Some(a) = t.and_then(|t| t.GetAttributes().ok()) {
                hardware = a.GetItem(&MFT_ENUM_HARDWARE_URL_Attribute, None).is_ok()
                    || a.GetItem(&MFT_ENUM_HARDWARE_VENDOR_ID_Attribute, None)
                        .is_ok();
                encoder = attr_string(&a, &MFT_FRIENDLY_NAME_Attribute).unwrap_or_else(|| {
                    if hardware {
                        "hardware encoder".into()
                    } else {
                        "Microsoft software encoder".into()
                    }
                });
            }
        }
    }
    Ok(Writer {
        w,
        encoder,
        hardware,
    })
}

/// Tries the requested codec in hardware, then H.264 in hardware, then
/// H.264 in software.
unsafe fn open_writer(
    p: &Params,
    gpu: &Gpu,
    mgr: &IMFDXGIDeviceManager,
) -> Result<(Writer, Codec)> {
    let mut chain = Vec::new();
    if std::env::var("SNIP_TEST_SOFTWARE").is_err() {
        if !hw_encoders(p.cfg.codec, Some(gpu.luid)).is_empty() {
            chain.push((p.cfg.codec, true));
        }
        if p.cfg.codec != Codec::H264 && !hw_encoders(Codec::H264, Some(gpu.luid)).is_empty() {
            chain.push((Codec::H264, true));
        }
    }
    // SNIP_TEST_SOFTWARE (test hook) leaves only this last link.
    chain.push((Codec::H264, false));
    let mut last = err("no encoder");
    for (codec, hw) in chain {
        match make_writer(&p.out, &p.cfg, codec, hw, mgr) {
            Ok(w) if hw && !w.hardware && codec != Codec::H264 => {
                // A software HEVC/AV1 encoder cannot keep up; prefer H.264.
                drop(w);
                last = err("software fallback refused");
            }
            Ok(w) => return Ok((w, codec)),
            Err(e) => last = e,
        }
        let _ = std::fs::remove_file(&p.out);
    }
    Err(last)
}

// ---------------------------------------------------------------------------
// Video processor (crop is a CopySubresourceRegion, scale + RGB->NV12 one blt)

struct Converter {
    vdev: ID3D11VideoDevice,
    vctx: ID3D11VideoContext,
    venum: ID3D11VideoProcessorEnumerator,
    vp: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    outputs: HashMap<usize, ID3D11VideoProcessorOutputView>,
}

impl Converter {
    unsafe fn new(
        gpu: &Gpu,
        src: &ID3D11Texture2D,
        sw: u32,
        sh: u32,
        cfg: &EncoderConfig,
    ) -> Result<Converter> {
        let vdev: ID3D11VideoDevice = gpu.device.cast()?;
        let vctx: ID3D11VideoContext = gpu.ctx.cast()?;
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: DXGI_RATIONAL {
                Numerator: cfg.fps,
                Denominator: 1,
            },
            InputWidth: sw,
            InputHeight: sh,
            OutputFrameRate: DXGI_RATIONAL {
                Numerator: cfg.fps,
                Denominator: 1,
            },
            OutputWidth: cfg.width,
            OutputHeight: cfg.height,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        let venum = vdev.CreateVideoProcessorEnumerator(&desc)?;
        let vp = vdev.CreateVideoProcessor(&venum, 0)?;
        let ivd = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let mut input = None;
        vdev.CreateVideoProcessorInputView(src, &venum, &ivd, Some(&mut input))?;
        let input = input.ok_or_else(|| err("input view"))?;
        if let Ok(v1) = vctx.cast::<ID3D11VideoContext1>() {
            v1.VideoProcessorSetStreamColorSpace1(&vp, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            v1.VideoProcessorSetOutputColorSpace1(&vp, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
        } else {
            // Usage 0, RGB full range; output BT.709 matrix, 16-235.
            vctx.VideoProcessorSetStreamColorSpace(
                &vp,
                0,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 },
            );
            vctx.VideoProcessorSetOutputColorSpace(
                &vp,
                &D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                    _bitfield: 0x4 | 0x10,
                },
            );
        }
        vctx.VideoProcessorSetStreamFrameFormat(&vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
        vctx.VideoProcessorSetStreamAutoProcessingMode(&vp, 0, false);
        let srect = RECT {
            left: 0,
            top: 0,
            right: sw as i32,
            bottom: sh as i32,
        };
        let drect = RECT {
            left: 0,
            top: 0,
            right: cfg.width as i32,
            bottom: cfg.height as i32,
        };
        vctx.VideoProcessorSetStreamSourceRect(&vp, 0, true, Some(&srect));
        vctx.VideoProcessorSetStreamDestRect(&vp, 0, true, Some(&drect));
        vctx.VideoProcessorSetOutputTargetRect(&vp, true, Some(&drect));
        Ok(Converter {
            vdev,
            vctx,
            venum,
            vp,
            input,
            outputs: HashMap::new(),
        })
    }

    unsafe fn blt(&mut self, dst: &ID3D11Texture2D) -> Result<()> {
        let key = dst.as_raw() as usize;
        if !self.outputs.contains_key(&key) {
            let ovd = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut ov = None;
            self.vdev
                .CreateVideoProcessorOutputView(dst, &self.venum, &ovd, Some(&mut ov))?;
            self.outputs
                .insert(key, ov.ok_or_else(|| err("output view"))?);
        }
        let ov = &self.outputs[&key];
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(self.input.clone())),
            ..Default::default()
        };
        let r = self
            .vctx
            .VideoProcessorBlt(&self.vp, ov, 0, std::slice::from_ref(&stream));
        ManuallyDrop::drop(&mut stream.pInputSurface);
        r
    }
}

// ---------------------------------------------------------------------------
// Capture side

/// COM pointers moved into the free-threaded FrameArrived handler. The
/// device is multithread protected.
struct CaptureTarget {
    ctx: ID3D11DeviceContext,
    latest: ID3D11Texture2D,
    region: D3D11_BOX,
    device: IDirect3DDevice,
    pool_size: Mutex<windows::Graphics::SizeInt32>,
}
unsafe impl Send for CaptureTarget {}
unsafe impl Sync for CaptureTarget {}

struct Capture {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

unsafe fn start_capture(
    hmon: isize,
    target: Arc<CaptureTarget>,
    shared: Arc<Shared>,
    cursor: bool,
    fps: u32,
) -> Result<Capture> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = interop.CreateForMonitor(HMONITOR(hmon as _))?;
    let size = item.Size()?;
    *target.pool_size.lock().unwrap() = size;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &target.device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        size,
    )?;
    let t = target.clone();
    pool.FrameArrived(&TypedEventHandler::<
        Direct3D11CaptureFramePool,
        windows::core::IInspectable,
    >::new(move |p, _| {
        let Some(p) = p.as_ref() else { return Ok(()) };
        let Ok(frame) = p.TryGetNextFrame() else {
            return Ok(());
        };
        let r = (|| -> Result<()> {
            let cs = frame.ContentSize()?;
            let tex: ID3D11Texture2D = frame
                .Surface()?
                .cast::<IDirect3DDxgiInterfaceAccess>()?
                .GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut d);
            let mut b = t.region;
            b.right = b.right.min(d.Width);
            b.bottom = b.bottom.min(d.Height);
            if b.right > b.left && b.bottom > b.top {
                t.ctx
                    .CopySubresourceRegion(&t.latest, 0, 0, 0, 0, &tex, 0, Some(&b));
                shared.captured.fetch_add(1, Ordering::Relaxed);
            }
            let mut ps = t.pool_size.lock().unwrap();
            if cs.Width != ps.Width || cs.Height != ps.Height {
                *ps = cs;
                let _ = p.Recreate(&t.device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, cs);
            }
            Ok(())
        })();
        let _ = frame.Close();
        let _ = r;
        Ok(())
    }))?;
    let session = pool.CreateCaptureSession(&item)?;
    let _ = session.SetIsCursorCaptureEnabled(cursor);
    let _ = session.SetIsBorderRequired(false);
    // WGC caps delivery at 60 Hz by default; ask for twice the output rate
    // so every tick sees a fresh frame (Windows 11 24H2 and later).
    let _ = session.SetMinUpdateInterval(windows::Foundation::TimeSpan {
        duration: 5_000_000 / fps.max(1) as i64,
    });
    session.StartCapture()?;
    Ok(Capture { session, pool })
}

// ---------------------------------------------------------------------------
// Engine thread

struct Timer(HANDLE);
impl Timer {
    fn new() -> Timer {
        unsafe {
            let h = CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
            .unwrap_or_default();
            Timer(h)
        }
    }
    fn sleep_hns(&self, hns: i64) {
        if hns <= 0 {
            return;
        }
        unsafe {
            let due = -hns;
            if !self.0.is_invalid() && SetWaitableTimer(self.0, &due, 0, None, None, false).is_ok()
            {
                WaitForSingleObject(self.0, INFINITE);
            } else {
                std::thread::sleep(Duration::from_nanos(hns as u64 * 100));
            }
        }
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn run(p: Params, shared: Arc<Shared>, init: mpsc::SyncSender<Result<StartInfo>>) -> Result<Stats> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
        let r = run_inner(&p, &shared, &init);
        if let Err(e) = &r {
            let _ = init.try_send(Err(e.clone()));
        }
        r
    }
}

unsafe fn run_inner(
    p: &Params,
    shared: &Arc<Shared>,
    init: &mpsc::SyncSender<Result<StartInfo>>,
) -> Result<Stats> {
    let gpu = create_gpu(Some(p.monitor.handle))?;
    let mut token = 0u32;
    let mut mgr = None;
    MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
    let mgr = mgr.ok_or_else(|| err("device manager"))?;
    mgr.ResetDevice(&gpu.device, token)?;

    // Region in monitor-local pixels.
    let m = &p.monitor.rect;
    let r = p.region.intersect(m).offset(-m.left, -m.top);
    if r.width() < 2 || r.height() < 2 {
        return Err(err("empty region"));
    }
    let (sw, sh) = (r.width() as u32, r.height() as u32);
    let td = D3D11_TEXTURE2D_DESC {
        Width: sw,
        Height: sh,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut latest = None;
    gpu.device.CreateTexture2D(&td, None, Some(&mut latest))?;
    let latest = latest.ok_or_else(|| err("texture"))?;
    // Start black so a missing first frame is not garbage.
    {
        let mut rtv = None;
        if gpu
            .device
            .CreateRenderTargetView(&latest, None, Some(&mut rtv))
            .is_ok()
        {
            if let Some(v) = rtv {
                gpu.ctx.ClearRenderTargetView(&v, &[0.0, 0.0, 0.0, 1.0]);
            }
        }
    }
    let mut conv = Converter::new(&gpu, &latest, sw, sh, &p.cfg)?;

    // Encoder surfaces. The allocator hands a texture out again only after
    // the encoder released it, so nothing in flight is overwritten.
    let mut alloc_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut alloc_ptr)?;
    let alloc = IMFVideoSampleAllocatorEx::from_raw(alloc_ptr);
    alloc.SetDirectXManager(&mgr)?;
    let mut aattrs = None;
    MFCreateAttributes(&mut aattrs, 2)?;
    let aattrs = aattrs.unwrap();
    aattrs.SetUINT32(
        &MF_SA_D3D11_BINDFLAGS,
        (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
    )?;
    aattrs.SetUINT32(&MF_SA_D3D11_USAGE, D3D11_USAGE_DEFAULT.0 as u32)?;
    let nv12 = video_type(&p.cfg, MFVideoFormat_NV12)?;
    alloc.InitializeSampleAllocatorEx(6, 24, &aattrs, &nv12)?;

    let (writer, codec) = open_writer(p, &gpu, &mgr)?;

    let dxgi: IDXGIDevice = gpu.device.cast()?;
    let wdev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
    let target = Arc::new(CaptureTarget {
        ctx: gpu.ctx.clone(),
        latest: latest.clone(),
        region: D3D11_BOX {
            left: r.left as u32,
            top: r.top as u32,
            front: 0,
            right: r.right as u32,
            bottom: r.bottom as u32,
            back: 1,
        },
        device: wdev,
        pool_size: Mutex::new(Default::default()),
    });
    // Test hook: GRAVESNIP_TEST_HEADLESS records black frames without
    // capturing the screen, for the audio tests.
    let capture = if std::env::var_os("GRAVESNIP_TEST_HEADLESS").is_some() {
        drop(target);
        None
    } else {
        Some(start_capture(
            p.monitor.handle,
            target,
            shared.clone(),
            p.show_cursor,
            p.cfg.fps,
        )?)
    };
    // WGC sends the first frame right after StartCapture.
    let t = std::time::Instant::now();
    while capture.is_some()
        && shared.captured.load(Ordering::Relaxed) == 0
        && t.elapsed() < Duration::from_millis(1000)
    {
        std::thread::sleep(Duration::from_millis(2));
    }

    let info = StartInfo {
        codec,
        encoder: writer.encoder.clone(),
        hardware: writer.hardware,
        adapter: gpu.name.clone(),
        width: p.cfg.width,
        height: p.cfg.height,
        fps: p.cfg.fps,
        bitrate_bps: p.cfg.bitrate_bps,
        audio_bitrate_bps: aac_bytes_per_sec(p.cfg.audio_bitrate_bps) * 8,
    };
    shared.clock.restart();
    let _ = init.send(Ok(info.clone()));

    let w = &writer.w;
    let fps = p.cfg.fps.max(1) as i64;
    let due = |k: i64| k * 10_000_000 / fps;
    let timer = Timer::new();
    let mut mixer = Mixer::new();
    let mut k: i64 = 0;
    let mut last_seq = u64::MAX;
    let mut fatal = None;
    while !shared.stop.load(Ordering::SeqCst) {
        if shared.clock.paused() {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let now = shared.clock.media_now();
        let t_k = due(k);
        if now < t_k {
            timer.sleep_hns((t_k - now).min(200_000));
            continue;
        }
        // Audio first: it lags real time a little so late packets fit.
        if let Err(e) = mixer.write(w, 1, shared, t_k - audio::LAG_HNS) {
            fatal = Some(e);
            break;
        }
        let seq = shared.captured.load(Ordering::Relaxed);
        let fresh = seq != last_seq;
        match alloc.AllocateSample() {
            Ok(sample) => {
                let r = (|| -> Result<()> {
                    let buf = sample.GetBufferByIndex(0)?;
                    let db: IMFDXGIBuffer = buf.cast()?;
                    let mut tp: *mut std::ffi::c_void = std::ptr::null_mut();
                    db.GetResource(&ID3D11Texture2D::IID, &mut tp)?;
                    let tex = ID3D11Texture2D::from_raw(tp);
                    conv.blt(&tex)?;
                    if let Ok(b2) = buf.cast::<IMF2DBuffer>() {
                        if let Ok(n) = b2.GetContiguousLength() {
                            let _ = buf.SetCurrentLength(n);
                        }
                    }
                    sample.SetSampleTime(t_k)?;
                    sample.SetSampleDuration(due(k + 1) - t_k)?;
                    w.WriteSample(0, &sample)?;
                    Ok(())
                })();
                if let Err(e) = r {
                    fatal = Some(e);
                    break;
                }
                shared.frames.fetch_add(1, Ordering::Relaxed);
                if fresh {
                    shared.unique.fetch_add(1, Ordering::Relaxed);
                } else {
                    shared.duplicated.fetch_add(1, Ordering::Relaxed);
                }
                last_seq = seq;
            }
            Err(_) => {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        k += 1;
    }
    drop(capture);
    let end = due(k);
    if fatal.is_none() && !shared.discard.load(Ordering::SeqCst) {
        // The sources still run: give their last packets (device latency
        // plus one poll) time to land so the file does not end in a gap.
        // Loopback sends nothing while the system is silent, hence the cap.
        let target = (end as i128 * audio::RATE as i128 / 10_000_000) as u64;
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_millis(150) {
            let srcs = shared.sources.lock().unwrap().clone();
            if srcs.iter().all(|s| !s.alive() || s.covers(target)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = mixer.write(w, 1, shared, end);
        w.Finalize()?;
    }
    if let Some(e) = fatal {
        return Err(e);
    }
    Ok(Stats {
        info,
        frames: shared.frames.load(Ordering::Relaxed),
        unique: shared.unique.load(Ordering::Relaxed),
        duplicated: shared.duplicated.load(Ordering::Relaxed),
        dropped: shared.dropped.load(Ordering::Relaxed),
        captured: shared.captured.load(Ordering::Relaxed),
        audio_frames: mixer.written(),
        duration: Duration::from_nanos(end as u64 * 100),
        sources: Vec::new(),
    })
}
