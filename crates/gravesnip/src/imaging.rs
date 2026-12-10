//! Image encoding and decoding through WIC.

use crate::capture::Frame;
use std::path::Path;
use windows::core::{Interface, GUID, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Bmp,
}

impl Format {
    pub fn from_ext(ext: &str) -> Option<Format> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" | "jpe" | "jfif" => Format::Jpeg,
            "gif" => Format::Gif,
            "bmp" => Format::Bmp,
            _ => return None,
        })
    }
    fn container(self) -> GUID {
        match self {
            Format::Png => GUID_ContainerFormatPng,
            Format::Jpeg => GUID_ContainerFormatJpeg,
            Format::Gif => GUID_ContainerFormatGif,
            Format::Bmp => GUID_ContainerFormatBmp,
        }
    }
}

thread_local! {
    static FACTORY: IWICImagingFactory = unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).expect("WIC factory")
    };
}

pub fn encode(frame: &Frame, fmt: Format) -> windows::core::Result<Vec<u8>> {
    unsafe {
        let stream =
            SHCreateMemStream(None).ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
        FACTORY.with(|f| -> windows::core::Result<()> {
            let enc = f.CreateEncoder(&fmt.container(), std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut fe = None;
            let mut props: Option<IPropertyBag2> = None;
            enc.CreateNewFrame(&mut fe, &mut props)?;
            let fe = fe.unwrap();
            if fmt == Format::Jpeg {
                if let Some(p) = &props {
                    let name = HSTRING::from("ImageQuality");
                    let opt = PROPBAG2 {
                        pstrName: windows::core::PWSTR(name.as_ptr() as *mut _),
                        ..Default::default()
                    };
                    let v = windows::Win32::System::Variant::VARIANT::from(0.95f32);
                    let _ = p.Write(1, &opt, &v);
                }
            }
            fe.Initialize(props.as_ref())?;
            fe.SetSize(frame.width, frame.height)?;
            // PNG keeps BGRA; JPEG/GIF/BMP get converted by WIC from BGR.
            let mut pf = if fmt == Format::Png {
                GUID_WICPixelFormat32bppBGRA
            } else {
                GUID_WICPixelFormat24bppBGR
            };
            fe.SetPixelFormat(&mut pf)?;
            let src = f.CreateBitmapFromMemory(
                frame.width,
                frame.height,
                &GUID_WICPixelFormat32bppBGRA,
                frame.stride,
                &frame.bgra,
            )?;
            if pf == GUID_WICPixelFormat32bppBGRA {
                fe.WriteSource(&src, std::ptr::null())?;
            } else {
                let conv = f.CreateFormatConverter()?;
                if fmt == Format::Gif {
                    let pal = f.CreatePalette()?;
                    pal.InitializeFromBitmap(&src, 256, false)?;
                    enc.SetPalette(&pal)?;
                    conv.Initialize(
                        &src,
                        &GUID_WICPixelFormat8bppIndexed,
                        WICBitmapDitherTypeErrorDiffusion,
                        &pal,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )?;
                    let mut p8 = GUID_WICPixelFormat8bppIndexed;
                    fe.SetPixelFormat(&mut p8)?;
                    fe.SetPalette(&pal)?;
                } else {
                    conv.Initialize(
                        &src,
                        &pf,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )?;
                }
                fe.WriteSource(&conv, std::ptr::null())?;
            }
            fe.Commit()?;
            enc.Commit()?;
            Ok(())
        })?;
        read_stream(&stream)
    }
}

unsafe fn read_stream(s: &IStream) -> windows::core::Result<Vec<u8>> {
    let mut stat = STATSTG::default();
    s.Stat(&mut stat, STATFLAG_NONAME)?;
    s.Seek(0, STREAM_SEEK_SET, None)?;
    let mut buf = vec![0u8; stat.cbSize as usize];
    let mut read = 0u32;
    s.Read(buf.as_mut_ptr() as _, buf.len() as u32, Some(&mut read))
        .ok()?;
    buf.truncate(read as usize);
    Ok(buf)
}

pub fn save(frame: &Frame, path: &Path) -> windows::core::Result<()> {
    let fmt = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_ext)
        .unwrap_or(Format::Png);
    let bytes = encode(frame, fmt)?;
    let tmp = path.with_extension("gravesnip-tmp");
    std::fs::write(&tmp, &bytes).map_err(|_| windows::core::Error::from(E_FAIL))?;
    std::fs::rename(&tmp, path).map_err(|_| windows::core::Error::from(E_FAIL))?;
    Ok(())
}

/// Loads any WIC readable image as BGRA (first frame).
pub fn load(path: &Path) -> windows::core::Result<Frame> {
    unsafe {
        FACTORY.with(|f| {
            let dec = f.CreateDecoderFromFilename(
                &HSTRING::from(path.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )?;
            decode_first(f, &dec)
        })
    }
}

#[allow(dead_code)] // used by clipboard::get_image
pub fn load_bytes(bytes: &[u8]) -> windows::core::Result<Frame> {
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))
            .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
        FACTORY.with(|f| {
            let dec = f.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            decode_first(f, &dec)
        })
    }
}

unsafe fn decode_first(
    f: &IWICImagingFactory,
    dec: &IWICBitmapDecoder,
) -> windows::core::Result<Frame> {
    let fr = dec.GetFrame(0)?;
    let conv = f.CreateFormatConverter()?;
    conv.Initialize(
        &fr,
        &GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone,
        None,
        0.0,
        WICBitmapPaletteTypeCustom,
    )?;
    let (mut w, mut h) = (0, 0);
    conv.GetSize(&mut w, &mut h)?;
    let stride = w * 4;
    let mut px = vec![0u8; (stride * h) as usize];
    conv.CopyPixels(std::ptr::null(), stride, &mut px)?;
    let _ = conv.cast::<IWICBitmapSource>();
    Ok(Frame {
        width: w,
        height: h,
        stride,
        bgra: px,
    })
}

/// Scales a frame by `s` (0 < s <= 1) with a box filter. Used to fit images
/// under size limits (OCR); not meant for display.
pub fn scale(f: &Frame, s: f32) -> Frame {
    let w = ((f.width as f32 * s).round() as u32).max(1);
    let h = ((f.height as f32 * s).round() as u32).max(1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let y0 = (y as f32 / s) as u32;
        let y1 = (((y + 1) as f32 / s) as u32).clamp(y0 + 1, f.height);
        for x in 0..w {
            let x0 = (x as f32 / s) as u32;
            let x1 = (((x + 1) as f32 / s) as u32).clamp(x0 + 1, f.width);
            let mut acc = [0u32; 4];
            for sy in y0..y1 {
                let row = (sy * f.stride) as usize;
                for sx in x0..x1 {
                    let i = row + sx as usize * 4;
                    for (c, a) in acc.iter_mut().enumerate() {
                        *a += f.bgra[i + c] as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    Frame {
        width: w,
        height: h,
        stride: w * 4,
        bgra: out,
    }
}
