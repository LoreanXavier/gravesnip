//! Capture feedback animations, as timing curves only (no drawing here).
//!
//! The values follow the original's storyboards (re/notes/xaml.md 4.4):
//! - "snapshot taken": flash fill 0 -> 0.4 -> 0 and white outline
//!   0 -> 1 -> 0 over 300 ms, peaking at 167 ms;
//! - "screenshot taken": flash 0.4 -> 0 and outline 1 -> 0, linear over
//!   100 ms; dim 1 -> 0 linear over 200 ms; freeform fill 0.4 -> 0 linear
//!   over 200 ms;
//! - toolbar fade out: slides up 72 DIP over 167 ms (spline 1,0 1,1) while
//!   its opacity holds 1 until 50 ms, then goes linearly to 0 at 250 ms.

/// A XAML KeySpline: cubic Bezier from (0,0) to (1,1) with control points
/// (x1,y1) and (x2,y2). Maps progress in time to progress in value.
#[derive(Clone, Copy, Debug)]
pub struct Spline(pub f64, pub f64, pub f64, pub f64);

impl Spline {
    fn bez(a: f64, b: f64, s: f64) -> f64 {
        // B(s) for P0=0, P1=a, P2=b, P3=1
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    }

    pub fn eval(&self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        // x(s) is monotonic for control x values in [0,1]: bisect.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if Self::bez(self.0, self.2, mid) < t {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Self::bez(self.1, self.3, (lo + hi) / 2.0)
    }
}

pub const LINEAR: Spline = Spline(0.0, 0.0, 1.0, 1.0);

/// One keyframe segment: from `v0` at `t0` to `v1` at `t1` (ms).
fn seg(t: f64, t0: f64, t1: f64, v0: f64, v1: f64, s: Spline) -> f64 {
    let p = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    v0 + (v1 - v0) * s.eval(p)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The overlay closes after a snip (rectangle, window, freeform).
    ScreenshotTaken,
    /// A flash over an area that stays undimmed (full screen snips).
    SnapshotTaken,
}

/// Everything the painter needs at one instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Opacity of the accent-coloured fill over the captured area.
    pub flash: f64,
    /// Opacity of the 4 DIP white outline around the captured area.
    pub outline: f64,
    /// Multiplier for the dim outside the selection.
    pub smoke: f64,
    /// Opacity of the accent fill inside a freeform path.
    pub freeform: f64,
    /// Toolbar offset in DIPs (negative is up) and opacity.
    pub toolbar_dy: f64,
    pub toolbar_opacity: f64,
    /// True once every curve has reached its end value.
    pub finished: bool,
}

pub const TOOLBAR_SLIDE_MS: f64 = 167.0;
pub const TOOLBAR_FADE_MS: f64 = 250.0;
pub const SNAPSHOT_MS: f64 = 300.0;
pub const SMOKE_MS: f64 = 200.0;
pub const FLASH_MS: f64 = 100.0;
pub const PEAK_MS: f64 = 167.0;

pub fn duration(k: Kind) -> f64 {
    match k {
        Kind::ScreenshotTaken => TOOLBAR_FADE_MS.max(SMOKE_MS),
        Kind::SnapshotTaken => SNAPSHOT_MS.max(TOOLBAR_FADE_MS),
    }
}

fn toolbar(t: f64) -> (f64, f64) {
    let dy = seg(
        t,
        0.0,
        TOOLBAR_SLIDE_MS,
        0.0,
        -72.0,
        Spline(1.0, 0.0, 1.0, 1.0),
    );
    let op = if t < 50.0 {
        1.0
    } else {
        seg(t, 50.0, TOOLBAR_FADE_MS, 1.0, 0.0, LINEAR)
    };
    (dy, op)
}

pub fn at(k: Kind, t_ms: f64) -> Frame {
    let t = t_ms.max(0.0);
    let (toolbar_dy, toolbar_opacity) = toolbar(t);
    match k {
        Kind::ScreenshotTaken => Frame {
            flash: seg(t, 0.0, FLASH_MS, 0.4, 0.0, LINEAR),
            outline: seg(t, 0.0, FLASH_MS, 1.0, 0.0, LINEAR),
            smoke: seg(t, 0.0, SMOKE_MS, 1.0, 0.0, LINEAR),
            freeform: seg(t, 0.0, SMOKE_MS, 0.4, 0.0, LINEAR),
            toolbar_dy,
            toolbar_opacity,
            finished: t >= duration(k),
        },
        Kind::SnapshotTaken => {
            let (flash, outline) = if t <= PEAK_MS {
                (
                    seg(t, 0.0, PEAK_MS, 0.0, 0.4, Spline(0.1, 0.0, 0.2, 1.0)),
                    seg(t, 0.0, PEAK_MS, 0.0, 1.0, Spline(0.06, 0.0, 0.0, 1.0)),
                )
            } else {
                (
                    seg(
                        t,
                        PEAK_MS,
                        SNAPSHOT_MS,
                        0.4,
                        0.0,
                        Spline(0.21, 0.0, 0.0, 1.0),
                    ),
                    seg(
                        t,
                        PEAK_MS,
                        SNAPSHOT_MS,
                        1.0,
                        0.0,
                        Spline(0.06, 0.0, 0.0, 1.0),
                    ),
                )
            };
            Frame {
                flash,
                outline,
                smoke: 1.0,
                freeform: 0.0,
                toolbar_dy,
                toolbar_opacity,
                finished: t >= duration(k),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn spline_ends_and_linear() {
        for s in [
            LINEAR,
            Spline(0.1, 0.0, 0.2, 1.0),
            Spline(1.0, 0.0, 1.0, 1.0),
        ] {
            assert!(close(s.eval(0.0), 0.0));
            assert!(close(s.eval(1.0), 1.0));
        }
        assert!(close(LINEAR.eval(0.3), 0.3));
        // Decelerate curve is ahead of linear, accelerate is behind.
        assert!(Spline(0.0, 0.0, 0.0, 1.0).eval(0.5) > 0.8);
        assert!(Spline(1.0, 0.0, 1.0, 1.0).eval(0.5) < 0.2);
    }

    #[test]
    fn screenshot_taken_curves() {
        let f = at(Kind::ScreenshotTaken, 0.0);
        assert!(close(f.flash, 0.4) && close(f.outline, 1.0) && close(f.smoke, 1.0));
        let f = at(Kind::ScreenshotTaken, 50.0);
        assert!(close(f.flash, 0.2) && close(f.outline, 0.5) && close(f.smoke, 0.75));
        assert!(close(f.toolbar_opacity, 1.0));
        let f = at(Kind::ScreenshotTaken, 100.0);
        assert!(
            close(f.flash, 0.0)
                && close(f.outline, 0.0)
                && close(f.smoke, 0.5)
                && close(f.freeform, 0.2)
        );
        let f = at(Kind::ScreenshotTaken, 150.0);
        assert!(close(f.toolbar_opacity, 0.5));
        let f = at(Kind::ScreenshotTaken, 167.0);
        assert!(close(f.toolbar_dy, -72.0));
        assert!(!f.finished);
        let f = at(Kind::ScreenshotTaken, 250.0);
        assert!(f.finished && close(f.toolbar_opacity, 0.0) && close(f.smoke, 0.0));
    }

    #[test]
    fn snapshot_taken_peaks_at_167() {
        let f = at(Kind::SnapshotTaken, 0.0);
        assert!(close(f.flash, 0.0) && close(f.outline, 0.0));
        let f = at(Kind::SnapshotTaken, 167.0);
        assert!(close(f.flash, 0.4) && close(f.outline, 1.0));
        let f = at(Kind::SnapshotTaken, 100.0);
        assert!(f.flash > 0.3 && f.flash < 0.4);
        let f = at(Kind::SnapshotTaken, 300.0);
        assert!(close(f.flash, 0.0) && close(f.outline, 0.0) && f.finished);
        assert!(!at(Kind::SnapshotTaken, 299.0).finished);
    }
}
