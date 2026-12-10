//! Frozen frame capture of every monitor, taken before the overlay shows.
//!
//! Order of preference: Windows.Graphics.Capture, then DXGI Desktop
//! Duplication, then GDI BitBlt. The D3D device is created once and kept.

use gravesnip_core::geometry::Rect;
use std::time::{Duration, Instant};
use windows::core::{Interface, BOOL};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// One monitor as the overlay needs it, in physical virtual-desktop pixels.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: isize,
    pub rect: Rect,
    #[allow(dead_code)] // work area, for placing toolbars off the taskbar
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
    pub name: String,
}

/// 32 bit BGRA pixels, alpha 255, top-down rows of `stride` bytes.
#[derive(Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bgra: Vec<u8>,
}

impl Frame {
    pub fn crop(&self, r: &Rect) -> Frame {
        let r = r.intersect(&Rect::xywh(0, 0, self.width as i32, self.height as i32));
        let (w, h) = (r.width() as u32, r.height() as u32);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in r.top..r.bottom {
            let o = y as usize * self.stride as usize + r.left as usize * 4;
            out.extend_from_slice(&self.bgra[o..o + w as usize * 4]);
        }
        Frame {
            width: w,
            height: h,
            stride: w * 4,
            bgra: out,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Wgc,
    Dxgi,
    Gdi,
}

pub struct Capturer {
    d3d: ID3D11Device,
    ctx: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    pub last_backend: Backend,
    pub last_ms: f64,
}

pub fn monitors() -> Vec<Monitor> {
    if let Some(v) = test_monitors() {
        return v;
    }
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
        let v = &mut *(lp.0 as *mut Vec<Monitor>);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let r = mi.monitorInfo.rcMonitor;
            let wk = mi.monitorInfo.rcWork;
            let len = mi
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(mi.szDevice.len());
            v.push(Monitor {
                handle: h.0 as isize,
                rect: Rect::new(r.left, r.top, r.right, r.bottom),
                work: Rect::new(wk.left, wk.top, wk.right, wk.bottom),
                dpi: dx,
                primary: mi.monitorInfo.dwFlags & 1 != 0,
                name: String::from_utf16_lossy(&mi.szDevice[..len]),
            });
        }
        true.into()
    }
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// Test hook: `GRAVESNIP_TEST_MONITORS="x,y,w,h,dpi;..."` replaces the
/// monitor list (physical px; the first is primary), so hidden-desktop
/// tests can try layouts and scale factors this machine does not have.
/// Only meant together with `GRAVESNIP_TEST_FRAME` (nothing real to capture).
fn test_monitors() -> Option<Vec<Monitor>> {
    let s = std::env::var("GRAVESNIP_TEST_MONITORS").ok()?;
    let v: Vec<Monitor> = s
        .split(';')
        .filter(|p| !p.trim().is_empty())
        .enumerate()
        .filter_map(|(i, p)| {
            let n: Vec<i32> = p
                .split(',')
                .map(|x| x.trim().parse().ok())
                .collect::<Option<_>>()?;
            if n.len() != 5 || n[2] <= 0 || n[3] <= 0 || n[4] <= 0 {
                return None;
            }
            let r = Rect::xywh(n[0], n[1], n[2], n[3]);
            Some(Monitor {
                handle: 0,
                rect: r,
                work: r,
                dpi: n[4] as u32,
                primary: i == 0,
                name: format!(r"\\.\TEST{}", i + 1),
            })
        })
        .collect();
    (!v.is_empty()).then_some(v)
}

pub fn virtual_rect(ms: &[Monitor]) -> Rect {
    ms.iter().fold(Rect::default(), |a, m| a.union(&m.rect))
}

impl Capturer {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let mut d3d = None;
            let mut ctx = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let r = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                Some(&[
                    D3D_FEATURE_LEVEL_11_1,
                    D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_10_1,
                ]),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                Some(&mut ctx),
            );
            if r.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut d3d),
                    None,
                    Some(&mut ctx),
                )?;
            }
            let d3d: ID3D11Device = d3d.unwrap();
            let dxgi: IDXGIDevice = d3d.cast()?;
            let winrt_device: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
            Ok(Capturer {
                d3d,
                ctx: ctx.unwrap(),
                winrt_device,
                last_backend: Backend::Wgc,
                last_ms: 0.0,
            })
        }
    }

    /// Captures all monitors. Never fails as a whole: each monitor falls
    /// back down the chain on its own.
    pub fn capture_all(&mut self, ms: &[Monitor], force: Option<Backend>) -> Vec<Frame> {
        let t = Instant::now();
        if let Some(frames) = test_frames(ms) {
            self.last_ms = t.elapsed().as_secs_f64() * 1000.0;
            return frames;
        }
        let mut used = Backend::Wgc;
        let frames = ms
            .iter()
            .map(|m| {
                let order: &[Backend] = match force {
                    Some(Backend::Gdi) => &[Backend::Gdi],
                    Some(Backend::Dxgi) => &[Backend::Dxgi, Backend::Gdi],
                    Some(Backend::Wgc) => &[Backend::Wgc, Backend::Gdi],
                    _ => &[Backend::Wgc, Backend::Dxgi, Backend::Gdi],
                };
                for b in order {
                    let r = match b {
                        Backend::Wgc => self.wgc(m),
                        Backend::Dxgi => self.dxgi(m),
                        Backend::Gdi => gdi(&m.rect),
                    };
                    if let Ok(f) = r {
                        if *b as u8 > used as u8 {
                            used = *b;
                        }
                        return f;
                    }
                }
                blank(&m.rect)
            })
            .collect();
        self.last_backend = used;
        self.last_ms = t.elapsed().as_secs_f64() * 1000.0;
        frames
    }

    fn wgc(&self, m: &Monitor) -> windows::core::Result<Frame> {
        unsafe {
            let interop =
                windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForMonitor(HMONITOR(m.handle as _))?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &self.winrt_device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                1,
                size,
            )?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            session.StartCapture()?;
            let deadline = Instant::now() + Duration::from_millis(400);
            let frame = loop {
                if let Ok(f) = pool.TryGetNextFrame() {
                    break f;
                }
                if Instant::now() > deadline {
                    let _ = session.Close();
                    let _ = pool.Close();
                    return Err(windows::core::Error::from(E_FAIL));
                }
                std::thread::sleep(Duration::from_micros(500));
            };
            let surface = frame.Surface()?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
            let tex: ID3D11Texture2D = access.GetInterface()?;
            let out = self.read_texture(&tex, None);
            let _ = frame.Close();
            let _ = session.Close();
            let _ = pool.Close();
            out
        }
    }

    fn dxgi(&self, m: &Monitor) -> windows::core::Result<Frame> {
        unsafe {
            let dxgi: IDXGIDevice = self.d3d.cast()?;
            let adapter = dxgi.GetAdapter()?;
            let mut i = 0;
            while let Ok(out) = adapter.EnumOutputs(i) {
                i += 1;
                let desc = out.GetDesc()?;
                if desc.Monitor.0 as isize != m.handle {
                    continue;
                }
                let out1: IDXGIOutput1 = out.cast()?;
                let dup = out1.DuplicateOutput(&self.d3d)?;
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res = None;
                // The first AcquireNextFrame can return a frame with no image
                // yet; retry until one with a present time arrives.
                for _ in 0..20 {
                    res = None;
                    dup.AcquireNextFrame(100, &mut info, &mut res)?;
                    if info.LastPresentTime != 0 {
                        break;
                    }
                    let _ = dup.ReleaseFrame();
                }
                let res = res.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
                let tex: ID3D11Texture2D = res.cast()?;
                let f = self.read_texture(&tex, None);
                let _ = dup.ReleaseFrame();
                return f;
            }
            Err(windows::core::Error::from(E_FAIL))
        }
    }

    fn read_texture(
        &self,
        tex: &ID3D11Texture2D,
        sub: Option<Rect>,
    ) -> windows::core::Result<Frame> {
        unsafe {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                return Err(windows::core::Error::from(E_NOTIMPL));
            }
            let r = sub.unwrap_or(Rect::xywh(0, 0, desc.Width as i32, desc.Height as i32));
            let (w, h) = (r.width() as u32, r.height() as u32);
            let sd = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut staging = None;
            self.d3d.CreateTexture2D(&sd, None, Some(&mut staging))?;
            let staging = staging.unwrap();
            let bx = D3D11_BOX {
                left: r.left as u32,
                top: r.top as u32,
                front: 0,
                right: r.right as u32,
                bottom: r.bottom as u32,
                back: 1,
            };
            self.ctx
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, tex, 0, Some(&bx));
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let stride = w * 4;
            let mut px = vec![0u8; (stride * h) as usize];
            for y in 0..h as usize {
                let src = std::slice::from_raw_parts(
                    (map.pData as *const u8).add(y * map.RowPitch as usize),
                    stride as usize,
                );
                px[y * stride as usize..(y + 1) * stride as usize].copy_from_slice(src);
            }
            self.ctx.Unmap(&staging, 0);
            for a in px.iter_mut().skip(3).step_by(4) {
                *a = 255;
            }
            Ok(Frame {
                width: w,
                height: h,
                stride,
                bgra: px,
            })
        }
    }
}

/// Test hook: `GRAVESNIP_TEST_FRAME=<image>` replaces the screen with that
/// image (top-left at the virtual desktop origin, black where it does not
/// reach). Screen capture sees nothing on a hidden test desktop.
pub fn test_frames(ms: &[Monitor]) -> Option<Vec<Frame>> {
    static CACHE: std::sync::OnceLock<Option<Frame>> = std::sync::OnceLock::new();
    let img = CACHE
        .get_or_init(|| {
            let p = std::env::var_os("GRAVESNIP_TEST_FRAME")?;
            crate::imaging::load(std::path::Path::new(&p)).ok()
        })
        .as_ref()?;
    let v = virtual_rect(ms);
    Some(
        ms.iter()
            .map(|m| {
                let mut f = blank(&m.rect);
                let src = Rect::xywh(
                    m.rect.left - v.left,
                    m.rect.top - v.top,
                    m.rect.width(),
                    m.rect.height(),
                );
                let part = img.crop(&src);
                for y in 0..part.height as usize {
                    let s = &part.bgra[y * part.stride as usize..][..part.width as usize * 4];
                    f.bgra[y * f.stride as usize..][..s.len()].copy_from_slice(s);
                }
                f
            })
            .collect(),
    )
}

fn blank(r: &Rect) -> Frame {
    let (w, h) = (r.width().max(1) as u32, r.height().max(1) as u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Frame {
        width: w,
        height: h,
        stride: w * 4,
        bgra: px,
    }
}

/// GDI fallback. CAPTUREBLT includes layered windows.
pub fn gdi(r: &Rect) -> windows::core::Result<Frame> {
    unsafe {
        let (w, h) = (r.width(), r.height());
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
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
        let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(mem, bmp.into());
        let ok = BitBlt(
            mem,
            0,
            0,
            w,
            h,
            Some(screen),
            r.left,
            r.top,
            SRCCOPY | CAPTUREBLT,
        );
        let mut px = vec![0u8; (w * h * 4) as usize];
        if ok.is_ok() {
            std::ptr::copy_nonoverlapping(bits as *const u8, px.as_mut_ptr(), px.len());
        }
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        ok?;
        for a in px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        Ok(Frame {
            width: w as u32,
            height: h as u32,
            stride: w as u32 * 4,
            bgra: px,
        })
    }
}
