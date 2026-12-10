//! Clipboard writer, built for the "paste right after the snip" case.
//!
//! `CF_DIBV5` is written synchronously in the same call that ends the
//! selection; Windows synthesizes `CF_DIB` and `CF_BITMAP` from it, so those
//! are never promised by us. The registered `PNG` format (what browsers,
//! Discord and Office prefer) is promised with delayed rendering, encoded
//! on a worker thread right away, and filled in as soon as it is ready, so
//! it survives even if we exit before anyone pastes. A paste that arrives
//! before the worker finishes gets it through WM_RENDERFORMAT.
//!
//! Order matters: `EmptyClipboard` sends WM_DESTROYCLIPBOARD to the
//! previous owner, which is often us, and that clears the pending image.
//! So the pending image is stored only after the clipboard was emptied.

use crate::capture::Frame;
use crate::imaging;
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT};

/// Message the owner window must route to [`fill`] (wparam = generation).
pub const WM_APP_CLIP_FILL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 32;

struct Pending {
    generation: u64,
    frame: Frame,
    png: Option<std::sync::Arc<Vec<u8>>>,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn open(owner: HWND) -> bool {
    for _ in 0..50 {
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    false
}

/// Bottom-up 32 bit DIB with an optional V5 header. Bottom-up because many
/// programs still read the height sign wrong for top-down DIBs.
fn dib(frame: &Frame, v5: bool) -> Option<HGLOBAL> {
    let hdr = if v5 {
        std::mem::size_of::<BITMAPV5HEADER>()
    } else {
        std::mem::size_of::<BITMAPINFOHEADER>()
    };
    let row = frame.width as usize * 4;
    let size = hdr + row * frame.height as usize;
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, size).ok()?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return None;
        }
        if v5 {
            let mut b = BITMAPV5HEADER {
                bV5Size: hdr as u32,
                bV5Width: frame.width as i32,
                bV5Height: frame.height as i32,
                bV5Planes: 1,
                bV5BitCount: 32,
                bV5Compression: BI_BITFIELDS,
                bV5SizeImage: (row * frame.height as usize) as u32,
                bV5RedMask: 0x00FF_0000,
                bV5GreenMask: 0x0000_FF00,
                bV5BlueMask: 0x0000_00FF,
                bV5AlphaMask: 0xFF00_0000,
                bV5CSType: 0x7352_4742, // 'sRGB'
                bV5Intent: 4,           // LCS_GM_IMAGES
                ..Default::default()
            };
            b.bV5Compression = BI_BITFIELDS;
            std::ptr::copy_nonoverlapping(&b as *const _ as *const u8, p, hdr);
        } else {
            let b = BITMAPINFOHEADER {
                biSize: hdr as u32,
                biWidth: frame.width as i32,
                biHeight: frame.height as i32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (row * frame.height as usize) as u32,
                ..Default::default()
            };
            std::ptr::copy_nonoverlapping(&b as *const _ as *const u8, p, hdr);
        }
        let dst = p.add(hdr);
        let h_px = frame.height as usize;
        for y in 0..h_px {
            let src = frame.bgra.as_ptr().add(y * frame.stride as usize);
            std::ptr::copy_nonoverlapping(src, dst.add((h_px - 1 - y) * row), row);
        }
        let _ = GlobalUnlock(h);
        Some(h)
    }
}

/// Puts the image on the clipboard. Returns once `CF_DIBV5` is set, which
/// is what makes it pasteable.
pub fn put_image(owner: HWND, frame: Frame) -> bool {
    let Some(h) = dib(&frame, true) else {
        return false;
    };
    if !open(owner) {
        unsafe {
            let _ = GlobalFree(Some(h));
        }
        return false;
    }
    let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let ok = unsafe {
        // May call `release` on this thread (we were the owner).
        let _ = EmptyClipboard();
        *PENDING.lock().unwrap() = Some(Pending {
            generation,
            frame: frame.clone(),
            png: None,
        });
        let ok = SetClipboardData(CF_DIBV5.0 as u32, Some(HANDLE(h.0))).is_ok();
        if ok {
            // Promise, filled by the worker below or by `render`.
            let _ = SetClipboardData(png_format(), None);
        } else {
            let _ = GlobalFree(Some(h));
        }
        let _ = CloseClipboard();
        ok
    };
    if ok {
        let owner_raw = owner.0 as isize;
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                );
            }
            let Ok(bytes) = imaging::encode(&frame, imaging::Format::Png) else {
                return;
            };
            let mut g = PENDING.lock().unwrap();
            if let Some(p) = g.as_mut().filter(|p| p.generation == generation) {
                p.png = Some(std::sync::Arc::new(bytes));
                drop(g);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(HWND(owner_raw as _)),
                        WM_APP_CLIP_FILL,
                        WPARAM(generation as usize),
                        LPARAM(0),
                    );
                }
            }
        });
    }
    ok
}

/// WM_APP_CLIP_FILL on the owner window: the PNG is ready; put it on the
/// clipboard now instead of waiting for someone to ask.
pub fn fill(owner: HWND, generation: u64) {
    let current = PENDING.lock().unwrap().as_ref().map(|p| p.generation);
    if current != Some(generation) || !open(owner) {
        return;
    }
    unsafe {
        if GetClipboardOwner().ok() == Some(owner) {
            render(png_format());
        }
        let _ = CloseClipboard();
    }
}

fn global(bytes: &[u8]) -> Option<HGLOBAL> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Some(h)
    }
}

/// WM_RENDERFORMAT: the clipboard is already open by the requester.
pub fn render(format: u32) {
    if format != png_format() {
        return;
    }
    let png = {
        let mut g = PENDING.lock().unwrap();
        let Some(p) = g.as_mut() else { return };
        if p.png.is_none() {
            // Asked before the worker finished: encode here.
            p.png = imaging::encode(&p.frame, imaging::Format::Png)
                .ok()
                .map(std::sync::Arc::new);
        }
        p.png.clone()
    };
    let h = png.and_then(|b| global(&b));
    if let Some(h) = h {
        unsafe {
            if SetClipboardData(format, Some(HANDLE(h.0))).is_err() {
                let _ = GlobalFree(Some(h));
            }
        }
    }
}

/// WM_RENDERALLFORMATS: we are going away, render everything still owed.
pub fn render_all(owner: HWND) {
    if !open(owner) {
        return;
    }
    unsafe {
        if GetClipboardOwner().ok() == Some(owner) {
            render(png_format());
        }
        let _ = CloseClipboard();
    }
}

/// WM_DESTROYCLIPBOARD: somebody else took over, drop our copy.
pub fn release() {
    *PENDING.lock().unwrap() = None;
}

pub fn put_text(owner: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            return false;
        };
        let p = GlobalLock(h) as *mut u16;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(h);
        if !open(owner) {
            let _ = GlobalFree(Some(h));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))).is_ok();
        let _ = CloseClipboard();
        release();
        ok
    }
}

#[allow(dead_code)] // editor paste (Ctrl+V), in progress on feat/editor
/// Reads an image from the clipboard (for "paste into editor").
pub fn get_image(owner: HWND) -> Option<Frame> {
    if !open(owner) {
        return None;
    }
    let out = unsafe {
        let png = png_format();
        if IsClipboardFormatAvailable(png).is_ok() {
            GetClipboardData(png).ok().and_then(|h| {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u8;
                let n = GlobalSize(g);
                let r = imaging::load_bytes(std::slice::from_raw_parts(p, n)).ok();
                let _ = GlobalUnlock(g);
                r
            })
        } else if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() {
            GetClipboardData(CF_DIB.0 as u32).ok().and_then(|h| {
                let g = HGLOBAL(h.0);
                let p = GlobalLock(g) as *const u8;
                let n = GlobalSize(g);
                let r = dib_to_frame(std::slice::from_raw_parts(p, n));
                let _ = GlobalUnlock(g);
                r
            })
        } else {
            None
        }
    };
    unsafe {
        let _ = CloseClipboard();
    }
    out
}

/// Parses a packed DIB (BITMAPINFOHEADER + optional masks + pixels).
#[allow(dead_code)] // used by get_image and the clipboard test
pub fn dib_to_frame(b: &[u8]) -> Option<Frame> {
    if b.len() < 40 {
        return None;
    }
    let rd = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let hsize = rd(0) as usize;
    let w = rd(4) as i32;
    let h = rd(8) as i32;
    let bpp = u16::from_le_bytes([b[14], b[15]]);
    let comp = rd(16);
    let clr_used = rd(32) as usize;
    if w <= 0 || h == 0 || !(bpp == 32 || bpp == 24) {
        return None;
    }
    let mut off = hsize;
    if comp == 3 && hsize == 40 {
        off += 12;
    }
    off += clr_used * 4;
    let (w, top_down, hh) = (w as usize, h < 0, h.unsigned_abs() as usize);
    let src_row = (w * bpp as usize / 8 + 3) & !3;
    if b.len() < off + src_row * hh {
        return None;
    }
    let mut px = vec![0u8; w * hh * 4];
    for y in 0..hh {
        let sy = if top_down { y } else { hh - 1 - y };
        let s = &b[off + sy * src_row..];
        for x in 0..w {
            let d = (y * w + x) * 4;
            if bpp == 32 {
                px[d..d + 3].copy_from_slice(&s[x * 4..x * 4 + 3]);
            } else {
                px[d..d + 3].copy_from_slice(&s[x * 3..x * 3 + 3]);
            }
            px[d + 3] = 255;
        }
    }
    Some(Frame {
        width: w as u32,
        height: hh as u32,
        stride: w as u32 * 4,
        bgra: px,
    })
}

#[cfg(test)]
mod tests {
    //! Runs against a private window station, so the real clipboard of the
    //! person at the PC is never touched. The outer test re-runs this test
    //! binary for the inner one, because switching window stations affects
    //! the whole process.
    use super::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn frame(seed: u8) -> Frame {
        let (w, h) = (97u32, 41u32);
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for (i, px) in bgra.chunks_mut(4).enumerate() {
            px.copy_from_slice(&[(i as u8).wrapping_mul(seed), seed, (i / 97) as u8, 255]);
        }
        Frame {
            width: w,
            height: h,
            stride: w * 4,
            bgra,
        }
    }

    unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_RENDERFORMAT => render(wp.0 as u32),
            WM_RENDERALLFORMATS => render_all(h),
            WM_DESTROYCLIPBOARD => release(),
            WM_APP_CLIP_FILL => fill(h, wp.0 as u64),
            _ => return unsafe { DefWindowProcW(h, m, wp, lp) },
        }
        LRESULT(0)
    }

    fn pump_until(done: &std::sync::atomic::AtomicBool) {
        let t = std::time::Instant::now();
        while !done.load(std::sync::atomic::Ordering::SeqCst) && t.elapsed().as_secs() < 20 {
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Reads what a pasting program would see, from another thread.
    fn read_formats() -> (Option<Frame>, Option<Frame>) {
        std::thread::spawn(|| unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
            assert!(open(HWND::default()));
            let dib = GetClipboardData(CF_DIB.0 as u32).ok().and_then(|h| {
                let g = HGLOBAL(h.0);
                let r = dib_to_frame(std::slice::from_raw_parts(
                    GlobalLock(g) as *const u8,
                    GlobalSize(g),
                ));
                let _ = GlobalUnlock(g);
                r
            });
            let png = GetClipboardData(png_format()).ok().and_then(|h| {
                let g = HGLOBAL(h.0);
                let r = imaging::load_bytes(std::slice::from_raw_parts(
                    GlobalLock(g) as *const u8,
                    GlobalSize(g),
                ))
                .ok();
                let _ = GlobalUnlock(g);
                r
            });
            let _ = CloseClipboard();
            (dib, png)
        })
        .join()
        .unwrap()
    }

    fn same(a: &Frame, b: &Frame) -> bool {
        a.width == b.width
            && a.height == b.height
            && (0..a.height as usize).all(|y| {
                let r = a.width as usize * 4;
                a.bgra[y * a.stride as usize..][..r]
                    .iter()
                    .zip(&b.bgra[y * b.stride as usize..][..r])
                    .enumerate()
                    .all(|(i, (x, y))| i % 4 == 3 || x == y)
            })
    }

    #[test]
    #[ignore = "run through clipboard_repeated_copies_paste"]
    fn clipboard_inner() {
        unsafe {
            let ws = CreateWindowStationW(None, 0, 0x37F, None).expect("window station");
            SetProcessWindowStation(ws).unwrap();
            let desk = CreateDesktopW(
                windows::core::w!("clip"),
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                0x01FF,
                None,
            )
            .expect("desktop");
            SetThreadDesktop(desk).unwrap();
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            let inst = GetModuleHandleW(None).unwrap();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_),
                hInstance: inst.into(),
                lpszClassName: windows::core::w!("cliptest"),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let owner = CreateWindowExW(
                Default::default(),
                windows::core::w!("cliptest"),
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
            )
            .unwrap();

            for seed in 1..=3u8 {
                let f = frame(seed);
                assert!(put_image(owner, f.clone()), "put {seed}");
                // A paste right away, before the PNG worker has finished.
                let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let d2 = done.clone();
                let reader = std::thread::spawn(move || {
                    let r = read_formats();
                    d2.store(true, std::sync::atomic::Ordering::SeqCst);
                    r
                });
                pump_until(&done);
                let (dib, png) = reader.join().unwrap();
                assert!(
                    dib.as_ref().is_some_and(|d| same(d, &f)),
                    "copy {seed}: CF_DIB missing or wrong"
                );
                assert!(
                    png.as_ref().is_some_and(|p| same(p, &f)),
                    "copy {seed}: PNG missing or wrong"
                );
            }
            // After the owner is gone the last image must still be there.
            let f = frame(9);
            assert!(put_image(owner, f.clone()));
            let t = std::time::Instant::now();
            while t.elapsed().as_millis() < 500 {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let _ = DestroyWindow(owner);
            let (dib, png) = read_formats();
            assert!(
                dib.as_ref().is_some_and(|d| same(d, &f)),
                "after exit: CF_DIB missing"
            );
            assert!(
                png.as_ref().is_some_and(|p| same(p, &f)),
                "after exit: PNG missing"
            );
        }
    }

    #[test]
    fn clipboard_repeated_copies_paste() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "clipboard::tests::clipboard_inner",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }
}
