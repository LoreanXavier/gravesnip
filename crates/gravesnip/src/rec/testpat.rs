//! Unattended recording test: `--test-record <seconds> <out.mp4> [codec]
//! [fps] [resolution]`. Opens a topmost, non-activating test-pattern window
//! (moving bar, noise block so VBR has something to spend bits on, frame
//! counter), records exactly that window's rectangle with system audio on,
//! writes `<out>.json` with the engine's counters and exits.
//!
//! Optional environment: `SNIP_TEST_PAUSE=<at>,<len>` pauses at `at`
//! seconds for `len` seconds; `SNIP_TEST_SIZE=<w>x<h>` sets the window size;
//! `SNIP_TEST_GIF=1` also exports `<out>.gif` (15 fps, 640 px wide).
//!
//! Audio check: `SNIP_TEST_AUDIO=1` records without a window or screen
//! capture (black frames, `GRAVESNIP_TEST_HEADLESS`), with the mic on
//! (`SNIP_TEST_MIC=<endpoint id>`; unset, the data folder's
//! `recording.mic_device` as the recording bar resolves it) and system
//! audio off unless `SNIP_TEST_SYSTEM=1`, then decodes the MP4's audio
//! track and reports peak and RMS per channel next to each source's own
//! counters. `GRAVESNIP_TEST_MIC_SINE` (rec/audio.rs) replaces the device
//! with a sine. `SNIP_TEST_SWITCH_MIC=<endpoint id>` switches mic halfway,
//! as the bar's mic menu does.
//!
//! Control bar mic menu: `SNIP_TEST_BAR_MIC=1` runs the real countdown and
//! control bar with headless frames, posts a click on the mic dropdown and
//! on the menu's 2nd device halfway, stops through the bar and reports what
//! the bar and the saved file show. Run it on the hidden desktop (the bar
//! is a window); `tests/overlay/bar-mic-menu.ps1` does.
//! With `SNIP_TEST_BAR_EARLY=1` it also picks the 2nd device while the
//! recording is still starting. With `SNIP_TEST_BAR_PLUG=<list>` and
//! `GRAVESNIP_TEST_MICS_FILE`, it writes that device list to the file
//! halfway (a mic plugged in) before clicking the dropdown.

use super::engine::{Recording, Stats};
use gravesnip_core::geometry::Rect;
use gravesnip_core::recording::{Codec, RecordingSettings, Resolution};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn wndproc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

fn parse_codec(s: &str) -> Codec {
    match s.to_ascii_lowercase().as_str() {
        "hevc" | "h265" => Codec::Hevc,
        "av1" => Codec::Av1,
        _ => Codec::H264,
    }
}

fn parse_res(s: &str) -> Resolution {
    match s.to_ascii_lowercase().as_str() {
        "1440" | "1440p" => Resolution::P1440,
        "1080" | "1080p" => Resolution::P1080,
        "720" | "720p" => Resolution::P720,
        _ => Resolution::Native,
    }
}

struct Painter {
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u32,
    w: i32,
    h: i32,
    font: HFONT,
    seed: u32,
}

impl Painter {
    unsafe fn new(w: i32, h: i32) -> Painter {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bmp =
            CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
        SelectObject(dc, bmp.into());
        let font = CreateFontW(
            h / 6,
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Consolas"),
        );
        SelectObject(dc, font.into());
        Painter {
            dc,
            bmp,
            bits: bits as *mut u32,
            w,
            h,
            font,
            seed: 0x1234_5678,
        }
    }

    unsafe fn draw(&mut self, n: u64, target: HDC) {
        let (w, h) = (self.w as usize, self.h as usize);
        let px = std::slice::from_raw_parts_mut(self.bits, w * h);
        // Gradient background, a vertical bar moving 8 px per frame, and a
        // noise block that changes every frame.
        for y in 0..h {
            let g = (y * 120 / h.max(1)) as u32 + 30;
            let row = &mut px[y * w..(y + 1) * w];
            for (x, p) in row.iter_mut().enumerate() {
                *p = (g << 16) | ((x * 90 / w.max(1)) as u32 + 20) << 8 | 60;
            }
        }
        let bx = (n as usize * 8) % w;
        for y in 0..h {
            for x in bx..(bx + 40).min(w) {
                px[y * w + x] = 0x00FF_FFFF;
            }
        }
        let (nw, nh) = ((w / 3).min(384), (h / 3).min(256));
        let (ox, oy) = (w - nw - 16.min(w - nw), h - nh - 16.min(h - nh));
        for y in 0..nh {
            for x in 0..nw {
                self.seed ^= self.seed << 13;
                self.seed ^= self.seed >> 17;
                self.seed ^= self.seed << 5;
                px[(oy + y) * w + ox + x] = self.seed & 0x00FF_FFFF;
            }
        }
        SetBkMode(self.dc, TRANSPARENT);
        SetTextColor(self.dc, COLORREF(0x0000_FFFF));
        let mut text: Vec<u16> = format!("frame {n}").encode_utf16().collect();
        let mut rc = RECT {
            left: 24,
            top: 24,
            right: self.w,
            bottom: self.h,
        };
        DrawTextW(
            self.dc,
            &mut text,
            &mut rc,
            DT_LEFT | DT_TOP | DT_SINGLELINE,
        );
        if FLASH_AT.load(std::sync::atomic::Ordering::Relaxed) != 0
            && in_burst(super::engine::now_hns())
        {
            px.fill(0x00FF_FFFF);
        }
        let _ = BitBlt(target, 0, 0, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteObject(self.font.into());
        }
    }
}

fn write_json(out: &std::path::Path, v: serde_json::Value) {
    let mut p = out.as_os_str().to_owned();
    p.push(".json");
    let _ = std::fs::write(
        PathBuf::from(p),
        serde_json::to_string_pretty(&v).unwrap_or_default(),
    );
}

fn stats_json(s: &Stats, seconds: f64, paused: f64) -> serde_json::Value {
    let expected = ((seconds - paused) * s.info.fps as f64).round();
    serde_json::json!({
        "ok": true,
        "codec": format!("{:?}", s.info.codec),
        "encoder": s.info.encoder,
        "hardware": s.info.hardware,
        "adapter": s.info.adapter,
        "width": s.info.width,
        "height": s.info.height,
        "fps": s.info.fps,
        "bitrate_bps": s.info.bitrate_bps,
        "audio_bitrate_bps": s.info.audio_bitrate_bps,
        "frames": s.frames,
        "unique": s.unique,
        "duplicated": s.duplicated,
        "dropped": s.dropped,
        "captured": s.captured,
        "audio_frames": s.audio_frames,
        "duration_s": s.duration.as_secs_f64(),
        "expected_frames_approx": expected,
        "paused_s": paused,
        "encoders_on_machine": super::engine::encoder_report().iter().map(|e| format!("{:?}: {} ({})", e.codec, e.name, e.vendor)).collect::<Vec<_>>(),
        "encoders_available": format!("{:?}", super::engine::encoders_available()),
        "encoders_on_capture_adapter": super::engine::encoders_on_primary_adapter().iter().map(|e| format!("{:?}: {} ({})", e.codec, e.name, e.vendor)).collect::<Vec<_>>(),
    })
}

pub fn run(args: &[String]) -> i32 {
    let seconds: f64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(5.0);
    let out = PathBuf::from(
        args.get(1)
            .cloned()
            .unwrap_or_else(|| "test-record.mp4".into()),
    );
    let out = if out.is_relative() {
        std::env::current_dir().unwrap_or_default().join(out)
    } else {
        out
    };
    let codec = args.get(2).map(|s| parse_codec(s)).unwrap_or_default();
    let fps: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
    let res = args.get(4).map(|s| parse_res(s)).unwrap_or_default();
    let pause = std::env::var("SNIP_TEST_PAUSE").ok().and_then(|v| {
        let (a, b) = v.split_once(',')?;
        Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?))
    });
    let (ww, wh) = std::env::var("SNIP_TEST_SIZE")
        .ok()
        .and_then(|v| {
            let (a, b) = v.split_once('x')?;
            Some((a.parse::<i32>().ok()?, b.parse::<i32>().ok()?))
        })
        .unwrap_or((1280, 720));

    // Hard stop so a hung encoder can never leave a topmost window behind.
    let limit = seconds + pause.map(|p| p.1).unwrap_or(0.0) + 25.0;
    let out2 = out.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(limit));
        write_json(&out2, serde_json::json!({"ok": false, "error": "watchdog"}));
        std::process::exit(3);
    });

    if std::env::var_os("SNIP_TEST_BAR_MIC").is_some() {
        return bar_mic_run(seconds, &out);
    }
    if std::env::var_os("SNIP_TEST_AUDIO").is_some() {
        return audio_run(seconds, &out, codec);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Some(mon) = crate::capture::monitors().into_iter().find(|m| m.primary) else {
            write_json(
                &out,
                serde_json::json!({"ok": false, "error": "no monitor"}),
            );
            return 2;
        };
        let (ww, wh) = (ww.min(mon.rect.width()), wh.min(mon.rect.height()));
        let x = mon.rect.left + (mon.rect.width() - ww) / 2;
        // The UI test puts the window at the top edge so the control bar
        // lands inside the recorded region (it must not show in the video).
        let y = if std::env::var("SNIP_TEST_UI").is_ok() {
            mon.rect.top
        } else {
            mon.rect.top + (mon.rect.height() - wh) / 2
        };
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("gravesnip.testpattern"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("gravesnip.testpattern"),
            w!("gravesnip test pattern"),
            WS_POPUP,
            x,
            y,
            ww,
            wh,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            write_json(&out, serde_json::json!({"ok": false, "error": "window"}));
            return 2;
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut painter = Painter::new(ww, wh);
        let dc = GetDC(Some(hwnd));
        let pump = || {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        };
        // Let DWM show the window before capture starts.
        let mut n = 0u64;
        for _ in 0..10 {
            pump();
            painter.draw(n, dc);
            n += 1;
            let _ = DwmFlush();
        }
        let mut wr = RECT::default();
        let _ = GetWindowRect(hwnd, &mut wr);
        let region = Rect::new(wr.left, wr.top, wr.right, wr.bottom);
        let settings = RecordingSettings {
            fps,
            codec,
            resolution: res,
            ..Default::default()
        };
        let refresh = refresh_rate(Some(&mon.name));
        let cfg = settings.resolve(
            region.width() as u32,
            region.height() as u32,
            refresh,
            |c| super::engine::encoders_available().contains(&c),
        );
        if std::env::var("SNIP_TEST_UI").is_ok() {
            return ui_flow(region, mon, seconds, &out, &mut painter, dc, hwnd, n);
        }
        let rec = match Recording::start(
            region,
            mon,
            cfg,
            false,
            String::new(),
            true,
            false,
            out.clone(),
        ) {
            Ok(r) => r,
            Err(e) => {
                write_json(
                    &out,
                    serde_json::json!({"ok": false, "error": format!("start: {e:?}")}),
                );
                let _ = DestroyWindow(hwnd);
                return 1;
            }
        };
        let t0 = Instant::now();
        if std::env::var("SNIP_TEST_TONE").is_ok() {
            start_tone();
        }
        let mut paused_for = 0.0;
        let mut in_pause = false;
        let total = seconds + pause.map(|p| p.1).unwrap_or(0.0);
        while t0.elapsed().as_secs_f64() < total {
            pump();
            painter.draw(n, dc);
            n += 1;
            if let Some((at, len)) = pause {
                let e = t0.elapsed().as_secs_f64();
                if !in_pause && paused_for == 0.0 && e >= at {
                    rec.pause();
                    in_pause = true;
                } else if in_pause && e >= at + len {
                    rec.resume();
                    in_pause = false;
                    paused_for = len;
                }
            }
            let _ = DwmFlush();
        }
        ReleaseDC(Some(hwnd), dc);
        let r = rec.stop_with_stats();
        let _ = DestroyWindow(hwnd);
        match r {
            Ok((_, s)) => {
                let mut j = stats_json(
                    &s,
                    seconds + pause.map(|p| p.1).unwrap_or(0.0),
                    pause.map(|p| p.1).unwrap_or(0.0),
                );
                j["pattern_frames_drawn"] = serde_json::json!(n);
                j["refresh"] = serde_json::json!(refresh);
                if std::env::var("SNIP_TEST_GIF").is_ok() {
                    let g = out.with_extension("gif");
                    let t = Instant::now();
                    let r = super::gif::export_gif(&out, &g, 15, 640);
                    j["gif"] = serde_json::json!({"ok": r.is_ok(), "error": r.err().map(|e| format!("{e:?}")), "ms": t.elapsed().as_millis() as u64});
                }
                write_json(&out, j);
                0
            }
            Err(e) => {
                write_json(
                    &out,
                    serde_json::json!({"ok": false, "error": format!("stop: {e:?}")}),
                );
                1
            }
        }
    }
}

/// Drives the real countdown and control bar: waits for the countdown,
/// pauses for 1 s at 40 %, stops through the bar's Stop action and reports
/// where the file was saved.
#[allow(clippy::too_many_arguments)]
unsafe fn ui_flow(
    region: Rect,
    mon: crate::capture::Monitor,
    seconds: f64,
    out: &std::path::Path,
    painter: &mut Painter,
    dc: HDC,
    hwnd: HWND,
    mut n: u64,
) -> i32 {
    let pump = || {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };
    let mut frame = |n: &mut u64| {
        pump();
        painter.draw(*n, dc);
        *n += 1;
        let _ = DwmFlush();
    };
    let t_begin = Instant::now();
    super::ui::test_snapshots(out.parent().map(|p| p.to_path_buf()));
    super::ui::begin(region, mon, None, None);
    while !super::ui::test_recording() && t_begin.elapsed() < Duration::from_secs(10) {
        frame(&mut n);
    }
    let countdown_s = t_begin.elapsed().as_secs_f64();
    let t0 = Instant::now();
    let (mut paused, mut resumed) = (false, false);
    while t0.elapsed().as_secs_f64() < seconds + 1.0 {
        let e = t0.elapsed().as_secs_f64();
        if !paused && e >= seconds * 0.4 {
            super::ui::test_click("pause");
            paused = true;
        } else if paused && !resumed && e >= seconds * 0.4 + 1.0 {
            super::ui::test_click("pause");
            resumed = true;
        }
        frame(&mut n);
    }
    let discard = std::env::var("SNIP_TEST_UI").is_ok_and(|v| v == "discard");
    let dir = crate::app::recordings_dir(&crate::app::settings());
    let list = |d: &std::path::Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    let before = list(&dir);
    super::ui::test_click(if discard { "discard" } else { "stop" });
    let t1 = Instant::now();
    let mut result = None;
    while result.is_none() && t1.elapsed() < Duration::from_secs(15) {
        frame(&mut n);
        result = super::ui::test_result();
    }
    ReleaseDC(Some(hwnd), dc);
    let _ = DestroyWindow(hwnd);
    let saved = result.flatten();
    // Files that appeared in the recordings folder during this test.
    let leftover: Vec<String> = list(&dir)
        .into_iter()
        .filter(|p| !before.contains(p) && Some(p) != saved.as_ref())
        .map(|p| p.display().to_string())
        .collect();
    let in_progress: Vec<String> = before
        .iter()
        .filter(|p| !list(&dir).contains(p))
        .map(|p| p.display().to_string())
        .collect();
    write_json(
        out,
        serde_json::json!({
            "ok": saved.is_some() != discard,
            "ui": true,
            "discard": discard,
            "new_files_besides_saved": leftover,
            "removed_files": in_progress,
            "saved": saved.as_ref().map(|p| p.display().to_string()),
            "countdown_to_recording_s": countdown_s,
            "stop_ms": t1.elapsed().as_millis() as u64,
            "mics": super::audio::list_mics().len(),
        }),
    );
    if saved.is_some() != discard {
        0
    } else {
        1
    }
}

/// Peak and RMS of a decoded audio track.
#[derive(Default, Debug)]
pub(crate) struct Levels {
    pub frames: u64,
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// From 1 s in, when every source has started, to 0.3 s before the
    /// end.
    pub rms_settled: [f32; 2],
    /// Peak over the same span: no start or end transient.
    pub peak_settled: [f32; 2],
    /// Frequency over the same span, from the left channel's upward
    /// crossings.
    pub hz: f32,
    /// Quiet frames at the very end (both channels under -40 dBFS).
    pub tail_silence_ms: f32,
    /// The longest quiet run (same threshold) inside the settled span: a
    /// gap in a source that should be continuous, like a sine.
    pub longest_quiet_ms: f32,
}

/// Decodes the first audio stream of `mp4` to 16-bit stereo PCM.
pub(crate) fn audio_levels(mp4: &std::path::Path) -> windows::core::Result<Levels> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::*;
    let mut pcm: Vec<[i16; 2]> = Vec::new();
    let rate;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(mp4.as_os_str()), None)?;
        let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(a, true)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        reader.SetCurrentMediaType(a, None, &t)?;
        let cur = reader.GetCurrentMediaType(a)?;
        rate = cur.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?.max(1) as usize;
        loop {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(a, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut p, None, Some(&mut len))?;
            let s = std::slice::from_raw_parts(p as *const i16, len as usize / 2);
            pcm.extend_from_slice(s.as_chunks::<2>().0);
            let _ = buf.Unlock();
        }
    }
    let v = |x: i16| x as f32 / 32768.0;
    let mut l = Levels {
        frames: pcm.len() as u64,
        ..Default::default()
    };
    let span = rate.min(pcm.len())..pcm.len().saturating_sub(rate * 3 / 10).max(rate);
    let span = span.start..span.end.max(span.start);
    let (mut sum, mut sum2) = ([0f64; 2], [0f64; 2]);
    for (i, f) in pcm.iter().enumerate() {
        for c in 0..2 {
            let x = v(f[c]);
            l.peak[c] = l.peak[c].max(x.abs());
            sum[c] += (x * x) as f64;
            if span.contains(&i) {
                sum2[c] += (x * x) as f64;
                l.peak_settled[c] = l.peak_settled[c].max(x.abs());
            }
        }
    }
    // Upward crossings with hysteresis, so codec noise around zero does
    // not count.
    let (mut up, mut armed) = (0u32, false);
    for f in &pcm[span.clone()] {
        if armed && f[0] > 1600 {
            up += 1;
            armed = false;
        } else if f[0] < -1600 {
            armed = true;
        }
    }
    for c in 0..2 {
        l.rms[c] = (sum[c] / pcm.len().max(1) as f64).sqrt() as f32;
        l.rms_settled[c] = (sum2[c] / span.len().max(1) as f64).sqrt() as f32;
    }
    l.hz = up as f32 / (span.len().max(1) as f32 / rate as f32);
    let quiet = pcm
        .iter()
        .rev()
        .take_while(|f| f[0].unsigned_abs() < 328 && f[1].unsigned_abs() < 328)
        .count();
    l.tail_silence_ms = quiet as f32 * 1000.0 / rate as f32;
    let (mut run, mut longest) = (0usize, 0usize);
    for f in &pcm[span] {
        if f[0].unsigned_abs() < 328 && f[1].unsigned_abs() < 328 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    l.longest_quiet_ms = longest as f32 * 1000.0 / rate as f32;
    Ok(l)
}

/// `SNIP_TEST_AUDIO=1`: see the module comment.
fn audio_run(seconds: f64, out: &std::path::Path, codec: Codec) -> i32 {
    std::env::set_var("GRAVESNIP_TEST_HEADLESS", "1");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let Some(mon) = crate::capture::monitors().into_iter().find(|m| m.primary) else {
        write_json(out, serde_json::json!({"ok": false, "error": "no monitor"}));
        return 2;
    };
    let r = &mon.rect;
    let region = Rect::new(r.left, r.top, r.left + 320, r.top + 240);
    let settings = RecordingSettings {
        fps: 30,
        codec,
        ..Default::default()
    };
    let cfg = settings.resolve(320, 240, 60, |c| {
        super::engine::encoders_available().contains(&c)
    });
    // The device as a recording from the bar picks it: the saved choice
    // while present, else the default. SNIP_TEST_MIC overrides.
    crate::app::load_settings_once();
    let mic = std::env::var("SNIP_TEST_MIC").unwrap_or_else(|_| {
        super::audio::mic_source_id(crate::app::settings().recording.mic_device.as_deref())
    });
    let system = std::env::var("SNIP_TEST_SYSTEM").is_ok_and(|v| v == "1");
    let mut rec = match Recording::start(
        region,
        mon,
        cfg,
        true,
        mic,
        system,
        false,
        out.to_path_buf(),
    ) {
        Ok(r) => r,
        Err(e) => {
            write_json(
                out,
                serde_json::json!({"ok": false, "error": format!("start: {e:?}")}),
            );
            return 1;
        }
    };
    // SNIP_TEST_SWITCH_MIC=<id>: switch device halfway, as the bar's mic
    // menu does during a recording.
    if let Ok(id) = std::env::var("SNIP_TEST_SWITCH_MIC") {
        std::thread::sleep(Duration::from_secs_f64(seconds / 2.0));
        rec.set_mic_device(id);
        std::thread::sleep(Duration::from_secs_f64(seconds / 2.0));
    } else {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }
    let (path, st) = match rec.stop_with_stats() {
        Ok(v) => v,
        Err(e) => {
            write_json(
                out,
                serde_json::json!({"ok": false, "error": format!("stop: {e:?}")}),
            );
            return 1;
        }
    };
    let sources: Vec<_> = st
        .sources
        .iter()
        .map(|s| {
            serde_json::json!({
                "source": if s.mic { "mic" } else { "system" },
                "device": s.device,
                "format": s.format,
                "started": s.started,
                "hresult": s.error.as_ref().map(|e| e.0.clone()),
                "error": s.error.as_ref().map(|e| e.1.clone()),
                "attempts": s.attempts,
                "frames": s.frames,
                "peak": s.peak,
                "mixed_frames": s.mixed_frames,
            })
        })
        .collect();
    let lv = audio_levels(&path);
    let j = match &lv {
        Ok(l) => serde_json::json!({
            "ok": true,
            "duration_s": st.duration.as_secs_f64(),
            "video_frames": st.frames,
            "audio_frames_written": st.audio_frames,
            "sources": sources,
            "decoded_frames": l.frames,
            "peak": l.peak,
            "rms": l.rms,
            "rms_settled": l.rms_settled,
            "peak_settled": l.peak_settled,
            "hz": l.hz,
            "tail_silence_ms": l.tail_silence_ms,
            "longest_quiet_ms": l.longest_quiet_ms,
        }),
        Err(e) => serde_json::json!({
            "ok": false,
            "error": format!("decode: {e:?}"),
            "sources": sources,
        }),
    };
    // Real-mic runs must leave no audio behind; the report is enough.
    if std::env::var_os("SNIP_TEST_KEEP").is_none() {
        let _ = std::fs::remove_file(&path);
    }
    write_json(out, j);
    if lv.is_ok() {
        0
    } else {
        1
    }
}

/// QPC (100 ns) origin of the A/V sync bursts; 0 = off.
static FLASH_AT: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// True during the first 100 ms of every second after FLASH_AT.
fn in_burst(t_hns: i64) -> bool {
    let t0 = FLASH_AT.load(std::sync::atomic::Ordering::Relaxed);
    t0 != 0 && t_hns >= t0 && (t_hns - t0) % 10_000_000 < 1_000_000
}

/// A/V sync check (`SNIP_TEST_TONE=1`): plays a quiet 1 kHz tone for the
/// first 100 ms of every second on the default output, while the pattern
/// flashes white over the same QPC interval. Both are timed by when they
/// reach the user: samples by their place behind the queued padding,
/// frames by the vsync DwmFlush waits for.
fn start_tone() {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    FLASH_AT.store(
        super::engine::now_hns() + 5_000_000,
        std::sync::atomic::Ordering::Relaxed,
    );
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let r = (|| -> windows::core::Result<()> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: 2,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 384000,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                300_000,
                0,
                &fmt,
                None,
            )?;
            let size = client.GetBufferSize()?;
            let rc: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            let mut phase = 0f32;
            loop {
                let pad = client.GetCurrentPadding()?;
                let n = size - pad;
                if n > 0 {
                    let now = super::engine::now_hns();
                    let p = rc.GetBuffer(n)? as *mut f32;
                    for i in 0..n as usize {
                        let t = now + ((pad as i64 + i as i64) * 10_000_000) / 48000;
                        let v = if in_burst(t) {
                            (phase * std::f32::consts::TAU).sin() * 0.1
                        } else {
                            0.0
                        };
                        phase = (phase + 1000.0 / 48000.0).fract();
                        *p.add(i * 2) = v;
                        *p.add(i * 2 + 1) = v;
                    }
                    rc.ReleaseBuffer(n, 0)?;
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        })();
        let _ = r;
    });
}

/// Refresh rate of a display by GDI device name (`\\.\DISPLAY1`), or of
/// the primary display.
pub(crate) fn refresh_rate(device: Option<&str>) -> u32 {
    unsafe {
        let mut dm = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let name = device.map(windows::core::HSTRING::from);
        let pn = name
            .as_ref()
            .map(|n| windows::core::PCWSTR(n.as_ptr()))
            .unwrap_or(windows::core::PCWSTR::null());
        if EnumDisplaySettingsW(pn, ENUM_CURRENT_SETTINGS, &mut dm).as_bool()
            && dm.dmDisplayFrequency > 1
        {
            dm.dmDisplayFrequency
        } else {
            60
        }
    }
}

/// `SNIP_TEST_BAR_MIC=1`: see the module comment.
fn bar_mic_run(seconds: f64, out: &std::path::Path) -> i32 {
    std::env::set_var("GRAVESNIP_TEST_HEADLESS", "1");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    crate::app::load_settings_once();
    let Some(mon) = crate::capture::monitors().into_iter().find(|m| m.primary) else {
        write_json(out, serde_json::json!({"ok": false, "error": "no monitor"}));
        return 2;
    };
    let r = &mon.rect;
    let region = Rect::new(r.left + 200, r.top + 200, r.left + 520, r.top + 440);
    let pump = |d: Duration| {
        let t = Instant::now();
        loop {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if t.elapsed() >= d {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    super::ui::begin(
        region,
        mon,
        None,
        Some(crate::recorder::AudioChoice {
            mic: true,
            system: false,
            mic_device: None,
        }),
    );
    let t0 = Instant::now();
    let early = std::env::var_os("SNIP_TEST_BAR_EARLY").is_some();
    let mut picked_while_starting = false;
    while !super::ui::test_recording() && t0.elapsed() < Duration::from_secs(10) {
        if early && !picked_while_starting && super::ui::test_starting() {
            super::ui::test_pick(1);
            picked_while_starting = true;
        }
        pump(Duration::from_millis(5));
    }
    let recording = super::ui::test_recording();
    let rec_mic_at_start = super::ui::test_rec_mic_id();
    pump(Duration::from_secs_f64(seconds / 2.0));
    let shape_before = super::ui::test_bar_shape();
    if let (Ok(list), Some(file)) = (
        std::env::var("SNIP_TEST_BAR_PLUG"),
        std::env::var_os("GRAVESNIP_TEST_MICS_FILE"),
    ) {
        let _ = std::fs::write(file, list);
        // The bar's 250 ms tick notices.
        pump(Duration::from_millis(700));
    }
    let shape_after = super::ui::test_bar_shape();
    super::ui::test_post_click("mic");
    pump(Duration::from_millis(300));
    let opened = super::ui::test_menu_open();
    // Rows: 0 Mute, 1 separator, 2 the default device, 3 the 2nd device.
    super::ui::test_post_menu_click(3);
    pump(Duration::from_millis(300));
    let closed = !super::ui::test_menu_open();
    let (mic_on, mic_device) = super::ui::test_mic_state();
    pump(Duration::from_secs_f64(seconds / 2.0));
    super::ui::test_post_click("stop");
    let t1 = Instant::now();
    let mut result = None;
    while result.is_none() && t1.elapsed() < Duration::from_secs(15) {
        pump(Duration::from_millis(20));
        result = super::ui::test_result();
    }
    let saved = result.flatten();
    let lv = saved.as_deref().map(audio_levels);
    let mut j = serde_json::json!({
        "recording": recording,
        "menu_opened": opened,
        "menu_closed_after_pick": closed,
        "mic_on": mic_on,
        "mic_device": mic_device,
        "saved": saved.is_some(),
        "picked_while_starting": picked_while_starting,
        "rec_mic_at_start": rec_mic_at_start,
        "multi_before": shape_before.0,
        "bar_w_before": shape_before.1,
        "multi_after": shape_after.0,
        "bar_w_after": shape_after.1,
    });
    let ok = match &lv {
        Some(Ok(l)) => {
            j["decoded_frames"] = l.frames.into();
            j["peak"] = serde_json::json!(l.peak);
            j["rms_settled"] = serde_json::json!(l.rms_settled);
            j["tail_silence_ms"] = l.tail_silence_ms.into();
            j["longest_quiet_ms"] = l.longest_quiet_ms.into();
            true
        }
        Some(Err(e)) => {
            j["error"] = format!("decode: {e:?}").into();
            false
        }
        None => false,
    };
    j["ok"] = ok.into();
    if let Some(p) = &saved {
        if std::env::var_os("SNIP_TEST_KEEP").is_none() {
            let _ = std::fs::remove_file(p);
        }
    }
    write_json(out, j);
    if ok {
        0
    } else {
        1
    }
}
