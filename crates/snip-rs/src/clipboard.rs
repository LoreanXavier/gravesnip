//! Clipboard writer, built for the "paste right after the snip" case.
//!
//! `CF_DIBV5` is written synchronously in the same call that ends the
//! selection. `CF_DIB` and the registered `PNG` format use delayed
//! rendering: we promise them now and produce them only when a program
//! asks, from the copy we keep. The resident window owns the clipboard and
//! handles WM_RENDERFORMAT / WM_RENDERALLFORMATS through `render`.

use crate::capture::Frame;
use crate::imaging;
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT};

static PENDING: Mutex<Option<Frame>> = Mutex::new(None);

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
    let hdr = if v5 { std::mem::size_of::<BITMAPV5HEADER>() } else { std::mem::size_of::<BITMAPINFOHEADER>() };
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
    let Some(h) = dib(&frame, true) else { return false };
    *PENDING.lock().unwrap() = Some(frame);
    if !open(owner) {
        unsafe {
            let _ = GlobalFree(Some(h));
        }
        return false;
    }
    let ok = unsafe {
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_DIBV5.0 as u32, Some(HANDLE(h.0))).is_ok();
        // Promises, filled in by `render`.
        let _ = SetClipboardData(CF_DIB.0 as u32, None);
        let _ = SetClipboardData(png_format(), None);
        let _ = CloseClipboard();
        ok
    };
    ok
}

/// WM_RENDERFORMAT: the clipboard is already open by the requester.
pub fn render(format: u32) {
    let guard = PENDING.lock().unwrap();
    let Some(f) = guard.as_ref() else { return };
    let h = if format == CF_DIB.0 as u32 {
        dib(f, false)
    } else if format == png_format() {
        imaging::encode(f, imaging::Format::Png).ok().and_then(|b| unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, b.len()).ok()?;
            let p = GlobalLock(h) as *mut u8;
            std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            let _ = GlobalUnlock(h);
            Some(h)
        })
    } else {
        None
    };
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
            render(CF_DIB.0 as u32);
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
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else { return false };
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
    Some(Frame { width: w as u32, height: hh as u32, stride: w as u32 * 4, bgra: px })
}
