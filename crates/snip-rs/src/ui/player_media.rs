//! Media work for the recording player that does not touch XAML: reading a
//! video's duration and size, and writing a trimmed copy. Runs on worker
//! threads (blocking WinRT calls), never on the XAML thread.

use std::path::Path;
use std::time::Duration;
use windows::core::{Result, HSTRING};
use windows::Foundation::TimeSpan;
use windows::Media::Editing::{MediaClip, MediaComposition};
use windows::Media::MediaProperties::MediaEncodingProfile;
use windows::Media::Transcoding::TranscodeFailureReason;
use windows::Storage::StorageFile;

/// What the player needs to know about a file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
}

fn file(p: &Path) -> Result<StorageFile> {
    StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_os_str()))?.join()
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
        Ok(Info {
            duration: Duration::from_nanos(ticks * 100),
            width: (size >> 32) as u32,
            height: size as u32,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a recording from the rec engine; skipped when the sample is
    /// missing. `SNIP_RS_SAMPLE_MP4` points at one.
    #[test]
    fn trim_keeps_size_and_cuts_duration() {
        let Some(src) = std::env::var_os("SNIP_RS_SAMPLE_MP4") else {
            return;
        };
        let src = std::path::PathBuf::from(src);
        let before = probe(&src).unwrap();
        let out = std::env::temp_dir().join("snip-rs-trim-test.mp4");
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
        let _ = std::fs::remove_file(out);
    }
}
