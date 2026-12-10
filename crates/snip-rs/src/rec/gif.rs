//! MP4 to animated GIF: Media Foundation source reader decodes to RGB32,
//! WIC scales, builds a palette per frame and writes the GIF with a frame
//! delay and the NETSCAPE2.0 loop extension.

use super::engine::{err, Result};
use std::path::Path;
use windows::core::{GUID, HSTRING};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromBuffer, PropVariantClear, PROPVARIANT,
};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_UI2;

unsafe fn set_meta(q: &IWICMetadataQueryWriter, name: &HSTRING, mut v: PROPVARIANT) -> Result<()> {
    let r = q.SetMetadataByName(name, &v);
    let _ = PropVariantClear(&mut v);
    r
}

fn ui2(v: u16) -> PROPVARIANT {
    let mut p = PROPVARIANT::default();
    unsafe {
        let inner = &mut *p.Anonymous.Anonymous;
        inner.vt = VT_UI2;
        inner.Anonymous.uiVal = v;
    }
    p
}

/// Writes `mp4` as an animated GIF at up to `fps` frames per second and at
/// most `max_width` pixels wide (aspect kept, never upscaled).
pub fn export_gif(mp4: &Path, out: &Path, fps: u32, max_width: u32) -> Result<()> {
    let fps = fps.clamp(1, 50);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(mp4.as_os_str()), &attrs)?;
        let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(vs, true)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(vs, None, &t)?;
        let cur = reader.GetCurrentMediaType(vs)?;
        let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as u32, size as u32);
        let stride = cur
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|s| s as i32)
            .unwrap_or((w * 4) as i32);
        let ow = w.min(max_width.max(16));
        let oh = ((h as u64 * ow as u64 + w as u64 / 2) / w.max(1) as u64).max(1) as u32;

        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let _ = std::fs::remove_file(out);
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(out.as_os_str()), GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatGif, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        if let Ok(q) = enc.GetMetadataQueryWriter() {
            let _ = set_meta(
                &q,
                &HSTRING::from("/appext/Application"),
                InitPropVariantFromBuffer(b"NETSCAPE2.0".as_ptr() as _, 11)?,
            );
            // Sub-block: size 3, id 1, loop count 0 (forever).
            let data = [3u8, 1, 0, 0, 0];
            let _ = set_meta(
                &q,
                &HSTRING::from("/appext/Data"),
                InitPropVariantFromBuffer(data.as_ptr() as _, data.len() as u32)?,
            );
        }

        let interval = 10_000_000i64 / fps as i64;
        let mut last_slot: Option<i64> = None;
        let mut n = 0u64;
        let mut cs_written = 0u64;
        let mut px = vec![0u8; (w * h * 4) as usize];
        loop {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample = None;
            reader.ReadSample(
                vs,
                0,
                None,
                Some(&mut flags),
                Some(&mut ts),
                Some(&mut sample),
            )?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            // One output frame per 1/fps slot: the first decoded frame that
            // falls into a new slot.
            let slot = (ts + interval / 2) / interval;
            if last_slot.is_some_and(|l| slot <= l) {
                continue;
            }
            last_slot = Some(slot);
            let buf = sample.ConvertToContiguousBuffer()?;
            let mut p = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut p, None, Some(&mut len))?;
            let row = (w * 4) as usize;
            let pitch = stride.unsigned_abs() as usize;
            for y in 0..h as usize {
                let sy = if stride < 0 { h as usize - 1 - y } else { y };
                if (sy + 1) * pitch <= len as usize {
                    std::ptr::copy_nonoverlapping(
                        p.add(sy * pitch),
                        px.as_mut_ptr().add(y * row),
                        row,
                    );
                }
            }
            buf.Unlock()?;

            let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGR, w * 4, &px)?;
            let src: IWICBitmapSource = if ow != w {
                let s = wic.CreateBitmapScaler()?;
                s.Initialize(&bmp, ow, oh, WICBitmapInterpolationModeFant)?;
                s.into()
            } else {
                bmp.into()
            };
            let pal = wic.CreatePalette()?;
            pal.InitializeFromBitmap(&src, 256, false)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(
                &src,
                &GUID_WICPixelFormat8bppIndexed,
                WICBitmapDitherTypeErrorDiffusion,
                &pal,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;

            let mut frame = None;
            let mut opts = None;
            enc.CreateNewFrame(&mut frame, &mut opts)?;
            let frame = frame.ok_or_else(|| err("gif frame"))?;
            frame.Initialize(opts.as_ref())?;
            frame.SetSize(ow, oh)?;
            let mut pf: GUID = GUID_WICPixelFormat8bppIndexed;
            frame.SetPixelFormat(&mut pf)?;
            frame.SetPalette(&pal)?;
            // Centiseconds, carrying the rounding so the total stays exact.
            n += 1;
            let total = (n * 100 + fps as u64 / 2) / fps as u64;
            let delay = (total - cs_written).max(1);
            cs_written += delay;
            if let Ok(q) = frame.GetMetadataQueryWriter() {
                set_meta(&q, &HSTRING::from("/grctlext/Delay"), ui2(delay as u16))?;
            }
            frame.WriteSource(&conv, std::ptr::null())?;
            frame.Commit()?;
        }
        if n == 0 {
            return Err(err("no frames"));
        }
        enc.Commit()?;
        stream.Commit(STGC_DEFAULT)?;
        Ok(())
    }
}
