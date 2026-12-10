//! Unattended recording test: `--test-record <seconds> <out.mp4> [codec]
//! [fps] [resolution]`. Opens a topmost, non-activating test-pattern window
//! (moving bar, noise block so VBR has something to spend bits on, frame
//! counter), records exactly that window's rectangle with system audio on,
//! writes `<out>.json` with the engine's counters and exits.
//!
//! Optional environment: `SNIP_TEST_PAUSE=<at>,<len>` pauses at `at`
//! seconds for `len` seconds; `SNIP_TEST_SIZE=<w>x<h>` sets the window size.

use super::engine::{Recording, Stats};
use snip_core::geometry::Rect;
use snip_core::recording::{Codec, RecordingSettings, Resolution};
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
        let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
        SelectObject(dc, bmp.into());
        let font = CreateFontW(h / 6, 0, 0, 0, 700, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Consolas"));
        SelectObject(dc, font.into());
        Painter { dc, bmp, bits: bits as *mut u32, w, h, font, seed: 0x1234_5678 }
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
        let mut rc = RECT { left: 24, top: 24, right: self.w, bottom: self.h };
        DrawTextW(self.dc, &mut text, &mut rc, DT_LEFT | DT_TOP | DT_SINGLELINE);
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
    let _ = std::fs::write(PathBuf::from(p), serde_json::to_string_pretty(&v).unwrap_or_default());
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
    let out = PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "test-record.mp4".into()));
    let out = if out.is_relative() { std::env::current_dir().unwrap_or_default().join(out) } else { out };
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

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Some(mon) = crate::capture::monitors().into_iter().find(|m| m.primary) else {
            write_json(&out, serde_json::json!({"ok": false, "error": "no monitor"}));
            return 2;
        };
        let (ww, wh) = (ww.min(mon.rect.width()), wh.min(mon.rect.height()));
        let x = mon.rect.left + (mon.rect.width() - ww) / 2;
        let y = mon.rect.top + (mon.rect.height() - wh) / 2;
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("snip-rs.testpattern"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("snip-rs.testpattern"),
            w!("snip-rs test pattern"),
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
        let settings = RecordingSettings { fps, codec, resolution: res, ..Default::default() };
        let refresh = refresh_rate();
        let cfg = settings.resolve(region.width() as u32, region.height() as u32, refresh, |c| super::engine::encoders_available().contains(&c));
        let rec = match Recording::start(region, mon, cfg, None, true, false, out.clone()) {
            Ok(r) => r,
            Err(e) => {
                write_json(&out, serde_json::json!({"ok": false, "error": format!("start: {e:?}")}));
                let _ = DestroyWindow(hwnd);
                return 1;
            }
        };
        let t0 = Instant::now();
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
                let mut j = stats_json(&s, seconds + pause.map(|p| p.1).unwrap_or(0.0), pause.map(|p| p.1).unwrap_or(0.0));
                j["pattern_frames_drawn"] = serde_json::json!(n);
                j["refresh"] = serde_json::json!(refresh);
                write_json(&out, j);
                0
            }
            Err(e) => {
                write_json(&out, serde_json::json!({"ok": false, "error": format!("stop: {e:?}")}));
                1
            }
        }
    }
}

/// Refresh rate of the primary display.
pub(crate) fn refresh_rate() -> u32 {
    unsafe {
        let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        if EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm).as_bool() && dm.dmDisplayFrequency > 1 {
            dm.dmDisplayFrequency
        } else {
            60
        }
    }
}
