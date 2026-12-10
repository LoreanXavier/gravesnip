//! Zoom, scroll and crop maths for the editor canvas.
//!
//! The view shows the (cropped) image scaled by `zoom`. When the scaled
//! image is smaller than the viewport it is centred; when larger, `scroll`
//! is the image point (in image pixels) at the viewport's top left.

use super::{Pt, RectF};

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 8.0;
/// Space kept around the image when fitting it to the window, view pixels.
pub const FIT_MARGIN: f32 = 24.0;

/// Zoom steps used by zoom in/out and Ctrl+wheel.
pub const STEPS: [f32; 17] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: f32,
    /// Top-left image point shown, used on an axis only when the image
    /// overflows the viewport on that axis.
    pub scroll: Pt,
    /// Viewport size in view pixels (DIPs).
    pub vw: f32,
    pub vh: f32,
    /// The visible part of the image (the crop), in image pixels.
    pub image: RectF,
}

impl View {
    pub fn new(image: RectF, vw: f32, vh: f32) -> View {
        let mut v = View {
            zoom: 1.0,
            scroll: Pt::new(image.x, image.y),
            vw,
            vh,
            image,
        };
        v.zoom = v.initial_zoom();
        v.clamp();
        v
    }

    /// 100% when the image fits, otherwise fit to window.
    pub fn initial_zoom(&self) -> f32 {
        self.fit_zoom().min(1.0)
    }

    pub fn fit_zoom(&self) -> f32 {
        let aw = (self.vw - 2.0 * FIT_MARGIN).max(1.0);
        let ah = (self.vh - 2.0 * FIT_MARGIN).max(1.0);
        (aw / self.image.w.max(1.0))
            .min(ah / self.image.h.max(1.0))
            .clamp(MIN_ZOOM, MAX_ZOOM)
    }

    /// Scaled image size in view pixels.
    pub fn content(&self) -> (f32, f32) {
        (self.image.w * self.zoom, self.image.h * self.zoom)
    }

    /// View pixel position of the image's top-left visible corner.
    pub fn origin(&self) -> Pt {
        let (cw, ch) = self.content();
        let x = if cw <= self.vw {
            (self.vw - cw) / 2.0 - (self.image.x) * self.zoom
        } else {
            -self.scroll.x * self.zoom
        };
        let y = if ch <= self.vh {
            (self.vh - ch) / 2.0 - (self.image.y) * self.zoom
        } else {
            -self.scroll.y * self.zoom
        };
        Pt::new(x, y)
    }

    pub fn to_view(&self, p: Pt) -> Pt {
        self.origin().add(p.scale(self.zoom))
    }

    pub fn to_image(&self, p: Pt) -> Pt {
        p.sub(self.origin()).scale(1.0 / self.zoom)
    }

    /// Keeps the scroll position inside the image.
    pub fn clamp(&mut self) {
        let (cw, ch) = self.content();
        let max_x = self.image.right() - self.vw / self.zoom;
        let max_y = self.image.bottom() - self.vh / self.zoom;
        self.scroll.x = if cw <= self.vw {
            self.image.x
        } else {
            self.scroll.x.clamp(self.image.x, max_x)
        };
        self.scroll.y = if ch <= self.vh {
            self.image.y
        } else {
            self.scroll.y.clamp(self.image.y, max_y)
        };
    }

    /// Sets the zoom keeping the image point under `anchor` (view pixels)
    /// where it is.
    pub fn zoom_at(&mut self, z: f32, anchor: Pt) {
        let z = z.clamp(MIN_ZOOM, MAX_ZOOM);
        let ip = self.to_image(anchor);
        self.zoom = z;
        self.scroll = Pt::new(ip.x - anchor.x / z, ip.y - anchor.y / z);
        self.clamp();
    }

    pub fn zoom_center(&mut self, z: f32) {
        self.zoom_at(z, Pt::new(self.vw / 2.0, self.vh / 2.0));
    }

    pub fn step_in(&self) -> f32 {
        STEPS
            .iter()
            .copied()
            .find(|s| *s > self.zoom + 1e-3)
            .unwrap_or(MAX_ZOOM)
    }

    pub fn step_out(&self) -> f32 {
        STEPS
            .iter()
            .rev()
            .copied()
            .find(|s| *s < self.zoom - 1e-3)
            .unwrap_or(MIN_ZOOM)
    }

    pub fn scroll_by(&mut self, dx: f32, dy: f32) {
        self.scroll = self.scroll.add(Pt::new(dx / self.zoom, dy / self.zoom));
        self.clamp();
    }

    pub fn resize(&mut self, vw: f32, vh: f32) {
        self.vw = vw;
        self.vh = vh;
        self.clamp();
    }

    pub fn can_scroll(&self) -> (bool, bool) {
        let (cw, ch) = self.content();
        (cw > self.vw + 0.5, ch > self.vh + 0.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropHandle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
    Move,
}

pub const CROP_MIN: f32 = 16.0;

/// Moves crop edges by a drag of `d` image pixels from `start`, inside
/// `bounds`, never smaller than CROP_MIN.
pub fn drag_crop(start: RectF, h: CropHandle, d: Pt, bounds: RectF) -> RectF {
    if h == CropHandle::Move {
        let x = (start.x + d.x).clamp(bounds.x, bounds.right() - start.w);
        let y = (start.y + d.y).clamp(bounds.y, bounds.bottom() - start.h);
        return RectF::new(x, y, start.w, start.h);
    }
    let (mut x0, mut y0, mut x1, mut y1) = (start.x, start.y, start.right(), start.bottom());
    if matches!(h, CropHandle::W | CropHandle::NW | CropHandle::SW) {
        x0 = (x0 + d.x).clamp(bounds.x, x1 - CROP_MIN);
    }
    if matches!(h, CropHandle::E | CropHandle::NE | CropHandle::SE) {
        x1 = (x1 + d.x).clamp(x0 + CROP_MIN, bounds.right());
    }
    if matches!(h, CropHandle::N | CropHandle::NW | CropHandle::NE) {
        y0 = (y0 + d.y).clamp(bounds.y, y1 - CROP_MIN);
    }
    if matches!(h, CropHandle::S | CropHandle::SW | CropHandle::SE) {
        y1 = (y1 + d.y).clamp(y0 + CROP_MIN, bounds.bottom());
    }
    RectF::new(x0, y0, x1 - x0, y1 - y0)
}

/// The crop handle under `p`; `tol` is in image pixels.
pub fn hit_crop(r: RectF, p: Pt, tol: f32) -> Option<CropHandle> {
    if !r.inflate(tol).contains(p) {
        return None;
    }
    let near = |a: f32, b: f32| (a - b).abs() <= tol;
    let (w, e, n, s) = (
        near(p.x, r.x),
        near(p.x, r.right()),
        near(p.y, r.y),
        near(p.y, r.bottom()),
    );
    Some(match (w, e, n, s) {
        (true, _, true, _) => CropHandle::NW,
        (_, true, true, _) => CropHandle::NE,
        (true, _, _, true) => CropHandle::SW,
        (_, true, _, true) => CropHandle::SE,
        (true, ..) => CropHandle::W,
        (_, true, ..) => CropHandle::E,
        (_, _, true, _) => CropHandle::N,
        (.., true) => CropHandle::S,
        _ => CropHandle::Move,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img() -> RectF {
        RectF::new(0.0, 0.0, 800.0, 500.0)
    }

    #[test]
    fn small_image_is_centred_at_100() {
        let v = View::new(img(), 1100.0, 640.0);
        assert_eq!(v.zoom, 1.0);
        assert_eq!(v.origin(), Pt::new(150.0, 70.0));
        assert_eq!(v.to_image(Pt::new(150.0, 70.0)), Pt::new(0.0, 0.0));
        assert_eq!(v.can_scroll(), (false, false));
    }

    #[test]
    fn large_image_fits() {
        let v = View::new(RectF::new(0.0, 0.0, 4000.0, 1000.0), 1000.0, 600.0);
        assert!((v.zoom - (952.0 / 4000.0)).abs() < 1e-4);
        let (cw, _) = v.content();
        assert!(cw <= 1000.0 - 2.0 * FIT_MARGIN + 0.01);
    }

    #[test]
    fn zoom_keeps_anchor_and_clamps() {
        let mut v = View::new(img(), 400.0, 300.0);
        v.zoom_at(2.0, Pt::new(200.0, 150.0));
        let a = v.to_view(Pt::new(400.0, 250.0));
        assert!(a.dist(Pt::new(200.0, 150.0)) < 1.0, "{a:?}");
        v.scroll_by(-10000.0, -10000.0);
        assert_eq!(v.scroll, Pt::new(0.0, 0.0));
        v.scroll_by(1e6, 1e6);
        assert_eq!(v.scroll, Pt::new(800.0 - 200.0, 500.0 - 150.0));
        assert_eq!(v.can_scroll(), (true, true));
    }

    #[test]
    fn steps() {
        let mut v = View::new(img(), 1100.0, 640.0);
        assert_eq!(v.step_in(), 1.25);
        assert_eq!(v.step_out(), 0.9);
        v.zoom = MAX_ZOOM;
        assert_eq!(v.step_in(), MAX_ZOOM);
    }

    #[test]
    fn cropped_view_maps_crop_origin() {
        let v = View::new(RectF::new(100.0, 50.0, 200.0, 100.0), 400.0, 200.0);
        assert_eq!(v.to_view(Pt::new(100.0, 50.0)), Pt::new(100.0, 50.0));
    }

    #[test]
    fn crop_drag_limits() {
        let b = img();
        let r = drag_crop(b, CropHandle::NW, Pt::new(100.0, 50.0), b);
        assert_eq!(r, RectF::new(100.0, 50.0, 700.0, 450.0));
        let r = drag_crop(r, CropHandle::E, Pt::new(-5000.0, 0.0), b);
        assert_eq!(r.w, CROP_MIN);
        let r = drag_crop(
            RectF::new(10.0, 10.0, 100.0, 100.0),
            CropHandle::Move,
            Pt::new(-50.0, 900.0),
            b,
        );
        assert_eq!(r, RectF::new(0.0, 400.0, 100.0, 100.0));
        let r = drag_crop(b, CropHandle::SE, Pt::new(100.0, 100.0), b);
        assert_eq!(r, b);
    }

    #[test]
    fn crop_hit() {
        let r = RectF::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(hit_crop(r, Pt::new(1.0, 1.0), 5.0), Some(CropHandle::NW));
        assert_eq!(hit_crop(r, Pt::new(50.0, 99.0), 5.0), Some(CropHandle::S));
        assert_eq!(
            hit_crop(r, Pt::new(50.0, 50.0), 5.0),
            Some(CropHandle::Move)
        );
        assert_eq!(hit_crop(r, Pt::new(150.0, 50.0), 5.0), None);
    }
}
