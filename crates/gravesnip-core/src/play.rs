//! Recording player logic: trim range and handles, time labels, and the
//! numbers shown by the Create GIF dialog. The XAML side only converts
//! pointer and key input and draws what this returns.

use std::time::Duration;

/// Shortest clip the trim handles allow.
pub const MIN_TRIM: Duration = Duration::from_millis(500);
/// Fine step of the arrow keys on a trim handle.
pub const FINE_STEP: Duration = Duration::from_millis(100);
/// Large step (Page Up / Page Down, or Ctrl+arrow).
pub const LARGE_STEP: Duration = Duration::from_secs(1);
/// Longest GIF the export makes; longer clips are cut to their start.
pub const GIF_MAX: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Start,
    End,
}

/// The part of a video that is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trim {
    pub duration: Duration,
    pub start: Duration,
    pub end: Duration,
}

impl Trim {
    /// The whole video.
    pub fn new(duration: Duration) -> Trim {
        Trim {
            duration,
            start: Duration::ZERO,
            end: duration,
        }
    }

    fn gap(&self) -> Duration {
        MIN_TRIM.min(self.duration)
    }

    /// Moves the start handle, keeping at least `MIN_TRIM` before the end.
    pub fn set_start(&mut self, t: Duration) {
        self.start = t.min(self.end.saturating_sub(self.gap()));
    }

    /// Moves the end handle, keeping at least `MIN_TRIM` after the start.
    pub fn set_end(&mut self, t: Duration) {
        self.end = t.min(self.duration).max(self.start + self.gap());
    }

    pub fn set(&mut self, h: Handle, t: Duration) {
        match h {
            Handle::Start => self.set_start(t),
            Handle::End => self.set_end(t),
        }
    }

    pub fn get(&self, h: Handle) -> Duration {
        match h {
            Handle::Start => self.start,
            Handle::End => self.end,
        }
    }

    /// Arrow-key step on a handle; `dir` is -1 or +1.
    pub fn step(&mut self, h: Handle, dir: i32, large: bool) {
        let s = if large { LARGE_STEP } else { FINE_STEP };
        let t = self.get(h);
        let t = if dir < 0 { t.saturating_sub(s) } else { t + s };
        self.set(h, t);
    }

    /// Length of the kept part.
    pub fn len(&self) -> Duration {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(&self) -> bool {
        self.len().is_zero()
    }

    /// True when nothing is cut off.
    pub fn is_full(&self) -> bool {
        self.start.is_zero() && self.end >= self.duration
    }

    /// Keeps the play head inside the kept part: past the end it wraps to
    /// the start (the player loops the selection while trimming).
    pub fn clamp_playhead(&self, t: Duration) -> Duration {
        if t < self.start || t >= self.end {
            self.start
        } else {
            t
        }
    }

    /// The handle under `x` on a track `width` pixels wide, within `tol`
    /// pixels; the nearer one wins when both are close.
    pub fn hit(&self, x: f64, width: f64, tol: f64) -> Option<Handle> {
        let ds = (x - x_of(self.start, width, self.duration)).abs();
        let de = (x - x_of(self.end, width, self.duration)).abs();
        match (ds <= tol, de <= tol) {
            (true, true) if de < ds => Some(Handle::End),
            (true, _) => Some(Handle::Start),
            (_, true) => Some(Handle::End),
            _ => None,
        }
    }
}

/// Time at `x` on a track `width` pixels wide (clamped to the track).
pub fn time_at(x: f64, width: f64, duration: Duration) -> Duration {
    if width <= 0.0 {
        return Duration::ZERO;
    }
    let f = (x / width).clamp(0.0, 1.0);
    Duration::from_secs_f64(duration.as_secs_f64() * f)
}

/// Position of `t` on a track `width` pixels wide.
pub fn x_of(t: Duration, width: f64, duration: Duration) -> f64 {
    if duration.is_zero() {
        return 0.0;
    }
    (t.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) * width
}

/// "0:07", "12:34" or "1:02:03" (whole seconds, rounded down).
pub fn fmt_time(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// GIF quality choice of the Create GIF dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    High,
    Low,
}

impl Quality {
    pub fn fps(self) -> u32 {
        match self {
            Quality::High => 24,
            Quality::Low => 12,
        }
    }

    /// Widest GIF of this quality (ours; never upscaled).
    pub fn max_width(self) -> u32 {
        match self {
            Quality::High => 1280,
            Quality::Low => 640,
        }
    }
}

/// What the GIF export makes from `start..end` of a video: the range
/// (cut to `GIF_MAX`), whether it was cut, and the frame size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GifPlan {
    pub start: Duration,
    pub end: Duration,
    pub cut: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

pub fn gif_plan(start: Duration, end: Duration, w: u32, h: u32, q: Quality) -> GifPlan {
    let cut = end.saturating_sub(start) > GIF_MAX;
    let end = if cut { start + GIF_MAX } else { end };
    let ow = w.min(q.max_width()).max(1);
    let oh = ((h as u64 * ow as u64 + w.max(1) as u64 / 2) / w.max(1) as u64).max(1) as u32;
    GifPlan {
        start,
        end,
        cut,
        width: ow,
        height: oh,
        fps: q.fps(),
    }
}

impl GifPlan {
    pub fn seconds(&self) -> f64 {
        self.end.saturating_sub(self.start).as_secs_f64()
    }

    /// Rough output size: about 0.08 bytes per pixel per frame for screen
    /// content after palette and LZW (ours, from test recordings).
    pub fn estimate_bytes(&self) -> u64 {
        let frames = (self.seconds() * self.fps as f64).ceil().max(1.0);
        (self.width as f64 * self.height as f64 * frames * 0.08) as u64
    }
}

/// File size label parts: (number text, true for MB). Below 1 MB in KB.
pub fn fmt_size(bytes: u64) -> (String, bool) {
    if bytes < 1024 * 1024 {
        (format!("{}", bytes.div_ceil(1024).max(1)), false)
    } else {
        (format!("{:.1}", bytes as f64 / (1024.0 * 1024.0)), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    /// Matrix VP-03 (`player::trim`): handles clamp, keep a minimum gap and
    /// step with the keys.
    #[test]
    fn player_trim() {
        let mut t = Trim::new(ms(10_000));
        assert!(t.is_full());
        t.set_start(ms(3_000));
        t.set_end(ms(2_000));
        assert_eq!(t.end, ms(3_500));
        t.set_start(ms(9_000));
        assert_eq!(t.start, ms(3_000));
        t.set_end(ms(20_000));
        assert_eq!(t.end, ms(10_000));
        assert!(!t.is_full());
        assert_eq!(t.len(), ms(7_000));
        t.step(Handle::Start, -1, false);
        assert_eq!(t.start, ms(2_900));
        t.step(Handle::End, -1, true);
        assert_eq!(t.end, ms(9_000));
        t.step(Handle::Start, -1, true);
        t.step(Handle::Start, -1, true);
        t.step(Handle::Start, -1, true);
        assert_eq!(t.start, Duration::ZERO);
        assert_eq!(t.clamp_playhead(ms(9_500)), Duration::ZERO);
        assert_eq!(t.clamp_playhead(ms(4_000)), ms(4_000));
    }

    #[test]
    fn short_video_trim() {
        let mut t = Trim::new(ms(300));
        t.set_end(ms(0));
        assert_eq!(t.end, ms(300));
        t.set_start(ms(200));
        assert_eq!(t.start, Duration::ZERO);
    }

    #[test]
    fn track_mapping_and_hits() {
        let d = ms(10_000);
        assert_eq!(time_at(250.0, 500.0, d), ms(5_000));
        assert_eq!(time_at(-5.0, 500.0, d), Duration::ZERO);
        assert_eq!(time_at(900.0, 500.0, d), d);
        assert_eq!(x_of(ms(2_500), 400.0, d), 100.0);
        let mut t = Trim::new(d);
        assert_eq!(t.hit(3.0, 500.0, 8.0), Some(Handle::Start));
        assert_eq!(t.hit(495.0, 500.0, 8.0), Some(Handle::End));
        assert_eq!(t.hit(250.0, 500.0, 8.0), None);
        t.set_start(ms(5_000));
        t.set_end(ms(5_500));
        // Both close: the nearer one.
        assert_eq!(t.hit(276.0, 500.0, 20.0), Some(Handle::End));
        assert_eq!(t.hit(251.0, 500.0, 20.0), Some(Handle::Start));
    }

    #[test]
    fn time_labels() {
        assert_eq!(fmt_time(ms(7_900)), "0:07");
        assert_eq!(fmt_time(Duration::from_secs(754)), "12:34");
        assert_eq!(fmt_time(Duration::from_secs(3723)), "1:02:03");
    }

    /// Matrix VP-08 (`export::gif_30s_limit`): longer clips keep their
    /// first 30 seconds.
    #[test]
    fn export_gif_30s_limit() {
        let p = gif_plan(ms(5_000), ms(50_000), 1920, 1080, Quality::High);
        assert!(p.cut);
        assert_eq!((p.start, p.end), (ms(5_000), ms(35_000)));
        assert_eq!((p.width, p.height, p.fps), (1280, 720, 24));
        let p = gif_plan(ms(0), ms(12_000), 800, 600, Quality::Low);
        assert!(!p.cut);
        assert_eq!((p.width, p.height, p.fps), (640, 480, 12));
        let small = gif_plan(ms(0), ms(1_000), 320, 200, Quality::High);
        assert_eq!((small.width, small.height), (320, 200));
    }

    #[test]
    fn gif_size_labels() {
        let p = gif_plan(ms(0), ms(10_000), 640, 480, Quality::Low);
        assert!(p.estimate_bytes() > 1024 * 1024);
        assert_eq!(fmt_size(1), ("1".into(), false));
        assert_eq!(fmt_size(2048), ("2".into(), false));
        assert_eq!(fmt_size(3 * 1024 * 1024 / 2), ("1.5".into(), true));
    }
}
