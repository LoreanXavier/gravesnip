//! `--bench-clipboard`: how long `clipboard::put_image` takes for a 4K
//! snip, measured in-process on a synthetic 3840x2160 frame (median of 20).
//!
//! Runs in a private window station, so the clipboard of the person at the
//! PC is never touched: clipboards belong to window stations.

use crate::capture::Frame;
use crate::clipboard;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_RENDERFORMAT => clipboard::render(wp.0 as u32),
        WM_RENDERALLFORMATS => clipboard::render_all(h),
        WM_DESTROYCLIPBOARD => clipboard::release(),
        clipboard::WM_APP_CLIP_FILL => clipboard::fill(h, wp.0 as u64),
        _ => return unsafe { DefWindowProcW(h, m, wp, lp) },
    }
    LRESULT(0)
}

fn synthetic(w: u32, h: u32, seed: u32) -> Frame {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let row = &mut bgra[(y * w * 4) as usize..][..(w * 4) as usize];
        for x in 0..w {
            let v = x
                .wrapping_mul(7)
                .wrapping_add(y.wrapping_mul(13))
                .wrapping_add(seed);
            row[(x * 4) as usize..][..4].copy_from_slice(&[
                v as u8,
                (v >> 3) as u8,
                (x ^ y) as u8,
                255,
            ]);
        }
    }
    Frame {
        width: w,
        height: h,
        stride: w * 4,
        bgra,
    }
}

fn pump_for(ms: u64) {
    let t = std::time::Instant::now();
    while t.elapsed().as_millis() < ms as u128 {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

pub fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        return 0.0;
    }
    v[(v.len() - 1) / 2]
}

/// Prints one JSON line with the timings; exit code 1 if the median is
/// over the 50 ms budget.
pub fn run() -> i32 {
    unsafe {
        let Ok(ws) = CreateWindowStationW(None, 0, 0x37F, None) else {
            eprintln!("no private window station");
            return 2;
        };
        if SetProcessWindowStation(ws).is_err() {
            return 2;
        }
        let Ok(desk) = CreateDesktopW(
            w!("bench"),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            0x01FF,
            None,
        ) else {
            return 2;
        };
        if SetThreadDesktop(desk).is_err() {
            return 2;
        }
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
        );
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: inst.into(),
            lpszClassName: w!("snip-rs.benchclip"),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let Ok(owner) = CreateWindowExW(
            Default::default(),
            w!("snip-rs.benchclip"),
            None,
            WS_OVERLAPPED,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(inst.into()),
            None,
        ) else {
            return 2;
        };
        let (w, h) = (3840u32, 2160u32);
        let mut times = Vec::new();
        for i in 0..20 {
            let f = synthetic(w, h, i);
            let t = std::time::Instant::now();
            let ok = clipboard::put_image(owner, f);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if !ok {
                eprintln!("put_image failed on run {i}");
                return 2;
            }
            times.push(ms);
            // Let the PNG worker finish outside the timed part.
            pump_for(300);
        }
        let _ = DestroyWindow(owner);
        let mut sorted = times.clone();
        let med = median(&mut sorted);
        let max = sorted.last().copied().unwrap_or(0.0);
        let line = serde_json::json!({"bench": "clipboard_put_image", "w": w, "h": h, "runs": times.len(), "median_ms": med, "max_ms": max, "budget_ms": 50.0, "pass": med <= 50.0, "runs_ms": times}).to_string();
        // The exe is a GUI program: print to the parent console if there is
        // one, and always leave the result next to the metrics.
        let _ = windows::Win32::System::Console::AttachConsole(
            windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
        println!("{line}");
        let p = crate::app::local_app_data()
            .join("snip-rs")
            .join("bench-clipboard.json");
        let _ = std::fs::write(p, &line);
        if med <= 50.0 {
            0
        } else {
            1
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn median_of_odd_and_even() {
        assert_eq!(super::median(&mut [3.0, 1.0, 2.0]), 2.0);
        assert_eq!(super::median(&mut [4.0, 1.0, 3.0, 2.0]), 2.0);
    }
}
