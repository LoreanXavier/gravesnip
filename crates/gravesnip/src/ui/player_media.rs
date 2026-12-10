//! Media work for the recording player that does not touch XAML: reading a
//! video's duration and size, writing a trimmed copy, and putting the file
//! on the clipboard. Probe and trim block, so they run on worker threads,
//! never on the XAML thread.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;
use windows::core::{w, Result, HSTRING};
use windows::Foundation::TimeSpan;
use windows::Media::Editing::{MediaClip, MediaComposition};
use windows::Media::MediaProperties::MediaEncodingProfile;
use windows::Media::Transcoding::TranscodeFailureReason;
use windows::Storage::StorageFile;
use windows::Win32::Foundation::{HANDLE, HWND};

/// What the player needs to know about a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
}

/// StorageFile refuses forward slashes (ERROR_BAD_PATHNAME).
fn file(p: &Path) -> Result<StorageFile> {
    let p = p.to_string_lossy().replace('/', "\\");
    StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join()
}

fn span(d: Duration) -> TimeSpan {
    TimeSpan {
        duration: (d.as_nanos() / 100) as i64,
    }
}

fn dur(t: TimeSpan) -> Duration {
    Duration::from_nanos(t.duration.max(0) as u64 * 100)
}

/// Duration and frame size of a video file (Media Foundation source reader).
pub fn probe(p: &Path) -> Result<Info> {
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt64;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        );
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(p.as_os_str()), None)?;
        let d = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
        let ticks = PropVariantToUInt64(&d).unwrap_or(0);
        let t = reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)?;
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (mut width, mut height) = ((size >> 32) as u32, size as u32);
        // HEVC streams carry a coded size padded to 16 or 32 rows (720 is
        // coded as 736); the display aperture has the real picture size.
        let mut area = MFVideoArea::default();
        let buf = std::slice::from_raw_parts_mut(
            &mut area as *mut MFVideoArea as *mut u8,
            std::mem::size_of::<MFVideoArea>(),
        );
        if t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, buf, None)
            .is_ok()
            && area.Area.cx > 0
            && area.Area.cy > 0
        {
            (width, height) = (area.Area.cx as u32, area.Area.cy as u32);
        }
        Ok(Info {
            duration: Duration::from_nanos(ticks * 100),
            width,
            height,
        })
    }
}

/// Writes `src` cut to `start..end` into `out` (replaced if present),
/// re-encoded with the source's own size and frame rate.
pub fn trim(src: &Path, out: &Path, start: Duration, end: Duration) -> Result<()> {
    let f = file(src)?;
    let clip = MediaClip::CreateFromFileAsync(&f)?.join()?;
    let total = dur(clip.OriginalDuration()?);
    let end = end.min(total);
    clip.SetTrimTimeFromStart(span(start))?;
    clip.SetTrimTimeFromEnd(span(total.saturating_sub(end)))?;
    let comp = MediaComposition::new()?;
    comp.Clips()?.Append(&clip)?;
    let profile = MediaEncodingProfile::CreateFromFileAsync(&f)?.join()?;
    // The profile copies the coded size; keep the picture size instead.
    let info = probe(src)?;
    if let Ok(v) = profile.Video() {
        if v.Width()? != info.width || v.Height()? != info.height {
            v.SetWidth(info.width)?;
            v.SetHeight(info.height)?;
        }
    }
    // The target must exist to get a StorageFile for it without folder
    // access; rendering replaces its contents.
    std::fs::write(out, b"").map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
    })?;
    let dest = file(out)?;
    let reason = comp
        .RenderToFileWithProfileAsync(
            &dest,
            windows::Media::Editing::MediaTrimmingPreference::Precise,
            &profile,
        )?
        .join()?;
    if reason != TranscodeFailureReason::None {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_FAIL,
            format!("render failed: {reason:?}"),
        ));
    }
    Ok(())
}

/// `file:///` URI for a local path, percent-encoding everything but
/// unreserved characters and separators (names have spaces, may have `#`).
pub fn file_uri(p: &Path) -> String {
    let mut out = String::from("file:///");
    for b in p.to_string_lossy().replace('\\', "/").bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// DROPFILES block for `paths`: header, then NUL-separated wide paths and
/// a final NUL.
pub fn drop_files(paths: &[&Path]) -> Vec<u8> {
    let mut wide: Vec<u16> = Vec::new();
    for p in paths {
        wide.extend(p.as_os_str().encode_wide());
        wide.push(0);
    }
    wide.push(0);
    // DROPFILES: pFiles, pt.x, pt.y, fNC, fWide.
    let mut b = Vec::with_capacity(20 + wide.len() * 2);
    for v in [20u32, 0, 0, 0, 1] {
        b.extend(v.to_le_bytes());
    }
    for w in wide {
        b.extend(w.to_le_bytes());
    }
    b
}

/// Puts files on the clipboard as a copy (Explorer, chat and mail paste
/// the file itself).
pub fn put_files(owner: HWND, paths: &[&Path]) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;
    let global = |bytes: &[u8]| unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let p = GlobalLock(h) as *mut u8;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(h);
        Some(h)
    };
    let Some(files) = global(&drop_files(paths)) else {
        return false;
    };
    // DROPEFFECT_COPY.
    let Some(effect) = global(&1u32.to_le_bytes()) else {
        unsafe {
            let _ = GlobalFree(Some(files));
        }
        return false;
    };
    unsafe {
        let mut open = false;
        for _ in 0..50 {
            if OpenClipboard(Some(owner)).is_ok() {
                open = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if !open {
            let _ = GlobalFree(Some(files));
            let _ = GlobalFree(Some(effect));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(files.0))).is_ok();
        if !ok {
            let _ = GlobalFree(Some(files));
        }
        let fmt = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if SetClipboardData(fmt, Some(HANDLE(effect.0))).is_err() {
            let _ = GlobalFree(Some(effect));
        }
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a recording from the rec engine; skipped when the sample is
    /// missing. `GRAVESNIP_SAMPLE_MP4` points at one.
    #[test]
    fn trim_keeps_size_and_cuts_duration() {
        let Some(src) = std::env::var_os("GRAVESNIP_SAMPLE_MP4") else {
            return;
        };
        let src = std::path::PathBuf::from(src);
        let before = probe(&src).unwrap();
        // Expected picture size, when given (HEVC samples code 720 as 736).
        if let Some(h) = std::env::var("GRAVESNIP_SAMPLE_HEIGHT")
            .ok()
            .and_then(|h| h.parse::<u32>().ok())
        {
            assert_eq!(before.height, h);
        }
        let out = std::env::temp_dir().join("gravesnip-trim-test.mp4");
        trim(
            &src,
            &out,
            Duration::from_millis(1000),
            Duration::from_millis(3000),
        )
        .unwrap();
        let after = probe(&out).unwrap();
        assert_eq!((after.width, after.height), (before.width, before.height));
        let d = after.duration.as_secs_f64();
        assert!((d - 2.0).abs() < 0.15, "trimmed to {d} s");
        if let Ok(keep) = std::env::var("GRAVESNIP_SAMPLE_KEEP") {
            let _ = std::fs::rename(&out, keep);
        }
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn drop_files_layout() {
        let b = drop_files(&[Path::new("C:\\a.mp4")]);
        assert_eq!(&b[..4], &20u32.to_le_bytes());
        assert_eq!(&b[16..20], &1u32.to_le_bytes());
        let wide: Vec<u16> = b[20..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        assert_eq!(String::from_utf16_lossy(&wide), "C:\\a.mp4\0\0");
    }

    #[test]
    fn file_uri_escapes() {
        assert_eq!(
            file_uri(Path::new("C:\\Rec\\Screen Recording #1 ü.mp4")),
            "file:///C:/Rec/Screen%20Recording%20%231%20%C3%BC.mp4"
        );
    }
}
