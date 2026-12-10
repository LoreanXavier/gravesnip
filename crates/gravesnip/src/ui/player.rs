//! The recording player: the main window's view after a screen recording
//! (matrix VP rows). Plays the MP4 in a MediaPlayerElement with our own
//! transport and trim bar, trims through `player_media`, exports GIFs with
//! `recorder::export_gif`, and saves, copies and shares the file.
//!
//! State lives per window on the XAML thread, like the image editor's.
//! MediaPlayer events are not used (they fire on other threads); the
//! position is read on each CompositionTarget::Rendering tick instead.

use super::editor_cmds::{scripted, shell_exec, temp_dir, StorageItems};
use super::markup::{find, load};
use super::player_media as media;
use super::player_xaml as px;
use crate::strings::{tr, S};
use gravesnip_core::play::{self, Handle, Quality, Trim};
use gravesnip_xaml as x;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Foundation::TimeSpan;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{IMediaPlaybackSource, MediaPlaybackState, MediaPlayer};
use windows::Win32::Foundation::HWND;
use windows_core::Interface;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Head,
    Handle(Handle),
}

/// Half the play head width: the track keeps it inside the bar.
const INSET: f64 = 7.0;

pub(super) struct PWin {
    hwnd: HWND,
    middle: x::FrameworkElement,
    right: x::FrameworkElement,
    body: x::FrameworkElement,
    player: MediaPlayer,
    /// The file the player was opened with.
    original: PathBuf,
    /// What is shown: the recording, or a trimmed copy of it.
    current: PathBuf,
    /// Name offered by Save as.
    name: String,
    duration: Duration,
    width: u32,
    height: u32,
    /// The shown file is somewhere the user keeps it (auto-saved, or saved
    /// with Save as). False for temp recordings and trimmed copies.
    saved: bool,
    trim: Option<Trim>,
    /// Handle the arrow keys move while trimming.
    sel: Handle,
    drag: Option<Drag>,
    busy: bool,
    toast_seq: u32,
    share_token: Option<i64>,
    script: Option<String>,
    last: Option<(u64, u64, bool)>,
}

thread_local! {
    static WINS: RefCell<Vec<PWin>> = const { RefCell::new(Vec::new()) };
    static TICKING: Cell<bool> = const { Cell::new(false) };
}

fn key(h: HWND) -> isize {
    h.0 as isize
}

fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}

pub(super) fn with<R>(h: isize, f: impl FnOnce(&mut PWin) -> R) -> Option<R> {
    WINS.with(|ws| {
        let mut ws = ws.try_borrow_mut().ok()?;
        let w = ws.iter_mut().find(|w| key(w.hwnd) == h)?;
        Some(f(w))
    })
}

pub fn has_video(hwnd: HWND) -> bool {
    WINS.with(|ws| ws.borrow().iter().any(|w| w.hwnd == hwnd))
}

/// True when closing or replacing the video would lose it.
pub fn unsaved(hwnd: HWND) -> bool {
    with(key(hwnd), |w| !w.saved).unwrap_or(false)
}

fn span(d: Duration) -> TimeSpan {
    TimeSpan {
        duration: (d.as_nanos() / 100) as i64,
    }
}

fn dur(t: TimeSpan) -> Duration {
    Duration::from_nanos(t.duration.max(0) as u64 * 100)
}

/// Sets the tooltip of a button whose meaning changes
/// (Play / Pause, Mute / Unmute).
fn set_tip(el: &x::FrameworkElement, t: &str) {
    if let Ok(v) = windows::Foundation::PropertyValue::CreateString(&HSTRING::from(t)) {
        let _ = x::ToolTipService::SetToolTip(el, &v);
    }
}

/// Deletes a trimmed copy we made (never the recording itself); a saved
/// trim was copied elsewhere by Save as.
fn remove_copy(original: &Path, current: &Path) {
    if current != original && is_temp(current) {
        let p = current.to_path_buf();
        // The player may hold the file a moment after its source changes.
        std::thread::spawn(move || {
            for _ in 0..10 {
                if std::fs::remove_file(&p).is_ok() || !p.exists() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }
}

fn is_temp(p: &Path) -> bool {
    p.parent() == Some(temp_dir().as_path())
}

fn source(path: &Path) -> windows::core::Result<IMediaPlaybackSource> {
    let uri = windows::Foundation::Uri::CreateUri(&HSTRING::from(media::file_uri(path)))?;
    MediaSource::CreateFromUri(&uri)?.cast()
}

/// Opens a recording in the player (any thread).
pub fn open(path: PathBuf) {
    std::thread::spawn(move || {
        let info = media::probe(&path);
        super::run(move || open_here(path, info));
    });
}

fn open_here(path: PathBuf, info: windows::core::Result<media::Info>) {
    let Some(main) = super::home::main_window() else {
        return;
    };
    // The same recording again (its notification after the player already
    // opened it): bring its window forward.
    let showing = WINS.with(|ws| {
        ws.borrow()
            .iter()
            .find(|w| w.original == path || w.current == path)
            .map(|w| w.hwnd)
    });
    if let Some(h) = showing {
        super::home::show_view(h, super::home::View::Player);
        super::show(h);
        return;
    }
    let info = match info {
        Ok(i) => i,
        Err(e) => {
            crate::metrics::note("player_probe_failed", &format!("{e:?}"));
            super::show(main);
            open_failed(key(main));
            return;
        }
    };
    let multi = crate::app::settings().multiple_windows;
    let target = if multi && super::editor::has_content(main) {
        super::home::new_window().unwrap_or(main)
    } else {
        main
    };
    let h = key(target);
    super::editor::ask_to_save(target, move || {
        let target = hwnd(h);
        super::editor::forget(target);
        drop_win(target);
        // Shown first: the element only plays once it is in a visible tree.
        super::home::show_view(target, super::home::View::Player);
        super::show(target);
        if let Err(e) = create(target, &path, info) {
            crate::metrics::note("player_open_failed", &format!("{e:?}"));
            drop_win(target);
            super::home::show_view(target, super::home::content_view(target));
            open_failed(h);
        }
    });
}

fn open_failed(h: isize) {
    let xaml = px::notice(
        tr(S::PlOpenFailed),
        "",
        None,
        tr(S::PlGifGotIt),
        super::is_dark(),
    );
    let _ = show_dialog(h, &xaml, |_| {}, |_| {});
}

/// Tags an error with the step that failed (for the metrics note).
fn at<T>(step: &str, r: windows::core::Result<T>) -> windows::core::Result<T> {
    r.map_err(|e| windows::core::Error::new(e.code(), format!("{step}: {}", e.message())))
}

fn create(hwnd: HWND, path: &Path, info: media::Info) -> windows::core::Result<()> {
    let page = super::home::page(hwnd)
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let middle = at("middle", load(&px::middle()))?;
    let right = at("right", load(&px::right()))?;
    let body = at("body", load(&px::body()))?;
    for (host, el) in [
        ("PlayerMiddle", &middle),
        ("PlayerRight", &right),
        ("PlayerBody", &body),
    ] {
        if let Some(p) = find::<x::Panel>(&page, host) {
            let c = p.Children()?;
            c.Clear()?;
            c.Append(&el.cast::<x::UIElement>()?)?;
        }
    }
    // Setting MediaPlayerElement.MediaPlayer fails with E_UNEXPECTED in
    // system XAML islands, so the element gets the source and its own
    // player is used. AutoPlay is off in the markup: nothing plays (or
    // sounds) before the player is set up below.
    let el: x::FrameworkElement = find(&body, "PlVideo")
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let dobj = el.cast::<x::IDependencyObject>()?;
    at(
        "source",
        source(path).and_then(|s| dobj.SetValue(&x::MediaPlayerElement::SourceProperty()?, &s)),
    )?;
    let player: MediaPlayer = at(
        "player",
        dobj.GetValue(&x::MediaPlayerElement::MediaPlayerProperty()?)
            .and_then(|p| p.cast()),
    )?;
    player.SetAutoPlay(false)?;
    if scripted() {
        // Hidden-desktop tests share the user's speakers.
        player.SetIsMuted(true)?;
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| crate::app::timestamp_name("Screen Recording", "mp4"));
    let w = PWin {
        hwnd,
        middle,
        right,
        body,
        player,
        original: path.to_path_buf(),
        current: path.to_path_buf(),
        name,
        duration: info.duration,
        width: info.width,
        height: info.height,
        saved: !is_temp(path),
        trim: None,
        sel: Handle::Start,
        drag: None,
        busy: false,
        toast_seq: 0,
        share_token: None,
        script: std::env::var("GRAVESNIP_EDITOR_SCRIPT").ok(),
        last: None,
    };
    wire(&w);
    WINS.with(|ws| ws.borrow_mut().push(w));
    with(key(hwnd), |w| w.sync());
    ensure_ticking();
    Ok(())
}

/// Stops playback and forgets the window's video (close, replace).
pub fn drop_win(hwnd: HWND) {
    let w = WINS.with(|ws| {
        let mut ws = ws.try_borrow_mut().ok()?;
        let i = ws.iter().position(|w| w.hwnd == hwnd)?;
        Some(ws.remove(i))
    });
    if let Some(w) = w {
        let _ = w.player.Pause();
        let _ = w.player.SetSource(None::<&IMediaPlaybackSource>);
        remove_copy(&w.original, &w.current);
        // The element owns the player; dropping it from the page ends both.
        if let Some(page) = super::home::page(hwnd) {
            for host in ["PlayerMiddle", "PlayerRight", "PlayerBody"] {
                if let Some(p) = find::<x::Panel>(&page, host) {
                    let _ = p.Children().and_then(|c| c.Clear());
                }
            }
        }
    }
}

/// Pauses the window's video (the settings page covers it).
pub fn pause(hwnd: HWND) {
    with(key(hwnd), |w| {
        let _ = w.player.Pause();
    });
}

fn ensure_ticking() {
    if TICKING.with(|t| t.replace(true)) {
        return;
    }
    let _ = x::CompositionTarget::Rendering(|_, _| {
        let hs: Vec<isize> = WINS.with(|ws| {
            ws.try_borrow()
                .map(|ws| ws.iter().map(|w| key(w.hwnd)).collect())
                .unwrap_or_default()
        });
        for h in hs {
            let script = with(h, |w| w.tick()).flatten();
            if let Some(s) = script {
                run_script(h, &s);
            }
        }
    })
    .map(|r| r.forget());
}

impl PWin {
    fn el<T: Interface>(&self, name: &str) -> Option<T> {
        find::<T>(&self.body, name)
            .or_else(|| find::<T>(&self.middle, name))
            .or_else(|| find::<T>(&self.right, name))
    }

    fn vis(&self, name: &str, on: bool) {
        if let Some(e) = self.el::<x::UIElement>(name) {
            let _ = e.SetVisibility(if on {
                x::Visibility::Visible
            } else {
                x::Visibility::Collapsed
            });
        }
    }

    fn text(&self, name: &str, t: &str) {
        if let Some(e) = self.el::<x::TextBlock>(name) {
            let _ = e.SetText(t);
        }
    }

    fn glyph(&self, name: &str, cp: u32) {
        if let Some(e) = self.el::<x::FontIcon>(name) {
            let _ = e.SetGlyph(&char::from_u32(cp).unwrap_or(' ').to_string());
        }
    }

    fn position(&self) -> Duration {
        self.player
            .PlaybackSession()
            .and_then(|s| s.Position())
            .map(dur)
            .unwrap_or_default()
    }

    fn playing(&self) -> bool {
        self.player
            .PlaybackSession()
            .and_then(|s| s.PlaybackState())
            .is_ok_and(|s| s == MediaPlaybackState::Playing)
    }

    fn opened(&self) -> bool {
        self.player
            .PlaybackSession()
            .and_then(|s| s.NaturalDuration())
            .is_ok_and(|d| d.duration > 0)
    }

    /// One line describing the playback session, for test scripts.
    fn state_line(&self) -> String {
        let session = self.player.PlaybackSession().ok();
        let state = session
            .as_ref()
            .and_then(|s| s.PlaybackState().ok())
            .map(|s| s.0)
            .unwrap_or(-1);
        let natural = session
            .as_ref()
            .and_then(|s| s.NaturalDuration().ok())
            .map(dur)
            .unwrap_or_default();
        let vw = session
            .as_ref()
            .and_then(|s| s.NaturalVideoWidth().ok())
            .unwrap_or(0);
        format!(
            "state={state} natural_ms={} pos_ms={} video_w={vw} duration_ms={} trim={:?} current={} saved={} busy={} muted={}\n",
            natural.as_millis(),
            self.position().as_millis(),
            self.duration.as_millis(),
            self.trim.map(|t| (t.start.as_millis(), t.end.as_millis())),
            self.current.display(),
            self.saved,
            self.busy,
            self.player.IsMuted().unwrap_or(false),
        )
    }

    fn seek(&mut self, t: Duration) {
        let t = t.min(self.duration);
        if let Ok(s) = self.player.PlaybackSession() {
            let _ = s.SetPosition(span(t));
        }
        self.last = None;
    }

    pub fn toggle_play(&mut self) {
        if self.playing() {
            let _ = self.player.Pause();
        } else {
            let pos = self.position();
            let at_end = match &self.trim {
                Some(t) => t.clamp_playhead(pos) != pos,
                None => pos + Duration::from_millis(50) >= self.duration,
            };
            if at_end {
                let start = self.trim.map(|t| t.start).unwrap_or_default();
                self.seek(start);
            }
            let _ = self.player.Play();
        }
        self.last = None;
    }

    fn toggle_mute(&mut self) {
        let m = !self.player.IsMuted().unwrap_or(false);
        let _ = self.player.SetIsMuted(m);
        self.sync_volume();
    }

    fn sync_volume(&self) {
        let muted = self.player.IsMuted().unwrap_or(false);
        let vol = self.player.Volume().unwrap_or(1.0);
        let cp = if muted || vol <= 0.0 { 0xE74F } else { 0xE767 };
        self.glyph("PlVolumeIcon", cp);
        self.glyph("PlMuteIcon", cp);
        if let Some(b) = self.el::<x::FrameworkElement>("PlMute") {
            let t = tr(if muted { S::PlUnmuteTip } else { S::PlMuteTip });
            set_tip(&b, t);
        }
    }

    /// Per-frame update; returns a pending test script once the media is
    /// open.
    fn tick(&mut self) -> Option<String> {
        let pos = self.position();
        let playing = self.playing();
        if let (Some(t), true) = (self.trim, playing) {
            if pos >= t.end {
                self.seek(t.start);
            }
        }
        if self.drag != Some(Drag::Head) {
            self.layout(pos, playing);
        }
        if self.script.is_some() && self.opened() {
            return self.script.take();
        }
        None
    }

    fn track_width(&self) -> f64 {
        self.el::<x::FrameworkElement>("PlTrack")
            .and_then(|t| t.ActualWidth().ok())
            .unwrap_or(0.0)
    }

    /// Places rail, progress, handles and play head for position `pos`.
    fn layout(&mut self, pos: Duration, playing: bool) {
        let width = self.track_width();
        let key = (pos.as_millis() as u64, width as u64, playing);
        if self.last == Some(key) {
            return;
        }
        self.last = Some(key);
        let w = (width - 2.0 * INSET).max(0.0);
        let d = self.duration;
        let at = |t: Duration| INSET + play::x_of(t, w, d);
        let place = |name: &str, left: f64, top: f64, width: Option<f64>| {
            if let Some(e) = self.el::<x::FrameworkElement>(name) {
                let _ = x::Canvas::SetLeft(&e, left);
                let _ = x::Canvas::SetTop(&e, top);
                if let Some(wd) = width {
                    let _ = e.SetWidth(wd.max(0.0));
                }
            }
        };
        place("PlRail", INSET, 22.0, Some(w));
        let head = at(pos);
        match self.trim {
            Some(t) => {
                let (a, b) = (at(t.start), at(t.end));
                place("PlKept", a, 22.0, Some(b - a));
                place("PlDone", a, 22.0, Some((head - a).max(0.0)));
                place("PlStartHandle", a - 12.0, 8.0, None);
                place("PlEndHandle", b, 8.0, None);
            }
            None => place("PlDone", INSET, 22.0, Some(head - INSET)),
        }
        place("PlHead", head - 7.0, 14.0, None);
        self.text("PlPos", &play::fmt_time(pos));
        let len = self.trim.map(|t| t.len()).unwrap_or(self.duration);
        self.text("PlLen", &play::fmt_time(len));
        self.glyph("PlPlayIcon", if playing { 0xF8AE } else { 0xF5B0 });
        if let Some(b) = self.el::<x::FrameworkElement>("PlPlay") {
            let t = tr(if playing { S::PlPause } else { S::PlPlay });
            set_tip(&b, t);
        }
    }

    fn sync(&mut self) {
        let trimming = self.trim.is_some();
        self.vis("PlTrim", !trimming);
        self.vis("PlTrimBar", trimming);
        self.vis("PlKept", trimming);
        self.vis("PlStartHandle", trimming);
        self.vis("PlEndHandle", trimming);
        self.vis("PlBusy", self.busy);
        if let Some(r) = self.el::<x::ProgressRing>("PlBusy") {
            let _ = r.SetIsActive(self.busy);
        }
        for n in [
            "PlApply", "PlCancel", "PlTrim", "PlSave", "PlCopy", "PlShare", "PlGif",
        ] {
            if let Some(c) = self.el::<x::Control>(n) {
                let _ = c.SetIsEnabled(!self.busy);
            }
        }
        self.sync_volume();
        self.last = None;
    }

    fn toast(&mut self, text: &str, busy: bool) {
        self.text("PlToastText", text);
        self.vis("PlToast", true);
        self.vis("PlToastRing", busy);
        if let Some(r) = self.el::<x::ProgressRing>("PlToastRing") {
            let _ = r.SetIsActive(busy);
        }
        self.toast_seq += 1;
        if busy {
            return;
        }
        let (h, seq) = (key(self.hwnd), self.toast_seq);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            super::run(move || {
                with(h, |w| {
                    if w.toast_seq == seq {
                        w.vis("PlToast", false);
                    }
                });
            });
        });
    }

    pub fn start_trim(&mut self) {
        if self.busy || self.trim.is_some() {
            return;
        }
        let _ = self.player.Pause();
        self.trim = Some(Trim::new(self.duration));
        self.sel = Handle::Start;
        self.sync();
    }

    pub fn cancel_trim(&mut self) {
        if self.busy {
            return;
        }
        self.trim = None;
        self.sync();
    }

    /// Enter: writes the kept part to a new temp file and shows it. The
    /// recording itself is never overwritten.
    pub fn apply_trim(&mut self) {
        let Some(t) = self.trim else { return };
        if self.busy {
            return;
        }
        if t.is_full() {
            self.cancel_trim();
            return;
        }
        let _ = self.player.Pause();
        self.busy = true;
        self.sync();
        let (h, src) = (key(self.hwnd), self.current.clone());
        let out = temp_dir().join(crate::app::timestamp_name("Trim", "mp4"));
        std::thread::spawn(move || {
            let r = media::trim(&src, &out, t.start, t.end).and_then(|_| media::probe(&out));
            super::run(move || {
                with(h, |w| {
                    w.busy = false;
                    match r.and_then(|info| source(&out).map(|s| (info, s))) {
                        Ok((info, s)) => {
                            let _ = w.player.SetSource(&s);
                            remove_copy(&w.original, &w.current);
                            w.current = out;
                            w.duration = info.duration;
                            w.saved = false;
                            w.trim = None;
                        }
                        Err(e) => {
                            crate::metrics::note("player_trim_failed", &format!("{e:?}"));
                            w.toast(tr(S::PlTrimFailed), false);
                        }
                    }
                    w.sync();
                });
            });
        });
    }

    fn step(&mut self, dir: i32, large: bool) {
        match self.trim.as_mut() {
            Some(t) => {
                t.step(self.sel, dir, large);
                let p = t.get(self.sel);
                self.seek(p);
            }
            None => {
                let s = if large { 5_000 } else { 1_000 };
                let pos = self.position();
                let p = if dir < 0 {
                    pos.saturating_sub(Duration::from_millis(s))
                } else {
                    pos + Duration::from_millis(s)
                };
                self.seek(p);
            }
        }
    }

    fn pointer(&mut self, x: f64, phase: u8) {
        let width = self.track_width();
        let w = (width - 2.0 * INSET).max(0.0);
        let x = x - INSET;
        let t = play::time_at(x, w, self.duration);
        match phase {
            0 => {
                self.drag = match self.trim.as_ref().and_then(|tr| tr.hit(x, w, 14.0)) {
                    Some(hd) => {
                        self.sel = hd;
                        Some(Drag::Handle(hd))
                    }
                    None => Some(Drag::Head),
                };
            }
            2 => {
                self.drag = None;
                self.last = None;
                return;
            }
            _ => {}
        }
        match self.drag {
            Some(Drag::Handle(hd)) => {
                if let Some(tr) = self.trim.as_mut() {
                    tr.set(hd, t);
                    let p = tr.get(hd);
                    self.seek(p);
                }
                let pos = self.position();
                self.layout(pos, false);
            }
            Some(Drag::Head) => {
                let t = self.trim.map(|tr| t.clamp(tr.start, tr.end)).unwrap_or(t);
                self.seek(t);
                self.last = None;
                self.layout(t, self.playing());
            }
            None => {}
        }
    }
}

fn click(root: &x::FrameworkElement, name: &str, h: isize, f: fn(isize)) {
    if let Some(b) = find::<x::ButtonBase>(root, name) {
        let _ = b.Click(move |_, _| f(h)).map(|r| r.forget());
    } else if let Some(m) = find::<x::MenuFlyoutItem>(root, name) {
        let _ = m.Click(move |_, _| f(h)).map(|r| r.forget());
    }
}

fn wire(w: &PWin) {
    let h = key(w.hwnd);
    let (m, r, b) = (&w.middle, &w.right, &w.body);
    click(m, "PlTrim", h, |h| {
        with(h, |w| w.start_trim());
    });
    click(m, "PlApply", h, |h| {
        with(h, |w| w.apply_trim());
    });
    click(m, "PlCancel", h, |h| {
        with(h, |w| w.cancel_trim());
    });
    click(r, "PlSave", h, |h| {
        save_as(h);
    });
    click(r, "PlCopy", h, copy);
    click(r, "PlShare", h, share);
    click(r, "PlGif", h, gif);
    click(r, "PlFolder", h, open_folder);
    click(r, "PlSettings", h, |h| super::home::settings_from(hwnd(h)));
    click(b, "PlPlay", h, |h| {
        with(h, |w| w.toggle_play());
    });
    click(b, "PlMute", h, |h| {
        with(h, |w| w.toggle_mute());
    });
    if let Some(s) = find::<x::RangeBase>(b, "PlVolumeSlider") {
        let _ = s
            .ValueChanged(move |_, a| {
                if let Some(v) = a.as_ref().and_then(|a| a.NewValue().ok()) {
                    with(h, |w| {
                        let _ = w.player.SetVolume(v / 100.0);
                        if v > 0.0 {
                            let _ = w.player.SetIsMuted(false);
                        }
                        w.sync_volume();
                    });
                }
            })
            .map(|r| r.forget());
    }
    if let Some(track) = find::<x::UIElement>(b, "PlTrack") {
        let at = |s: &windows_core::Ref<windows_core::IInspectable>,
                  a: &x::PointerRoutedEventArgs| {
            let el: x::UIElement = s.as_ref()?.cast().ok()?;
            Some(a.GetCurrentPoint(&el).ok()?.Position().ok()?.x as f64)
        };
        let _ = track
            .PointerPressed(move |s, a| {
                let Some(a) = a.as_ref() else { return };
                let Some(px) = at(&s, a) else { return };
                if let (Some(el), Ok(p)) = (
                    s.as_ref().and_then(|s| s.cast::<x::UIElement>().ok()),
                    a.Pointer(),
                ) {
                    let _ = el.CapturePointer(&p);
                }
                with(h, |w| w.pointer(px, 0));
                let _ = a.SetHandled(true);
            })
            .map(|r| r.forget());
        let _ = track
            .PointerMoved(move |s, a| {
                let Some(a) = a.as_ref() else { return };
                let Some(px) = at(&s, a) else { return };
                with(h, |w| {
                    if w.drag.is_some() {
                        w.pointer(px, 1);
                    }
                });
            })
            .map(|r| r.forget());
        let _ = track
            .PointerReleased(move |s, a| {
                let Some(a) = a.as_ref() else { return };
                if let (Some(el), Ok(p)) = (
                    s.as_ref().and_then(|s| s.cast::<x::UIElement>().ok()),
                    a.Pointer(),
                ) {
                    let _ = el.ReleasePointerCapture(&p);
                }
                with(h, |w| w.pointer(0.0, 2));
            })
            .map(|r| r.forget());
        let _ = track
            .PointerCaptureLost(move |_, _| {
                with(h, |w| w.drag = None);
            })
            .map(|r| r.forget());
    }
}

/// Keys while the player is shown (called from the page's KeyDown).
pub fn on_key(h: isize, k: i32, ctrl: bool) -> bool {
    let trimming = with(h, |w| w.trim.is_some()).unwrap_or(false);
    match (ctrl, k) {
        (false, 32) => with(h, |w| w.toggle_play()).is_some(),
        (false, 77) => with(h, |w| w.toggle_mute()).is_some(),
        (true, 69) => with(h, |w| w.start_trim()).is_some(),
        (false, 13) if trimming => with(h, |w| w.apply_trim()).is_some(),
        (false, 27) if trimming => with(h, |w| w.cancel_trim()).is_some(),
        (_, 37) | (_, 39) | (false, 33) | (false, 34) => {
            let dir = if k == 37 || k == 34 { -1 } else { 1 };
            let large = ctrl || k == 33 || k == 34;
            with(h, |w| w.step(dir, large)).is_some()
        }
        (true, 83) => {
            save_as(h);
            true
        }
        (true, 67) => {
            copy(h);
            true
        }
        (true, 71) => {
            gif(h);
            true
        }
        (true, 78) => {
            super::home::new_capture();
            true
        }
        _ => false,
    }
}

/// Save as: copies the shown file (the trimmed copy after a trim) to a
/// chosen MP4. Returns true when saved.
pub fn save_as(h: isize) -> bool {
    let Some((src, name)) = with(h, |w| (w.current.clone(), w.name.clone())) else {
        return false;
    };
    let dir = crate::app::recordings_dir(&crate::app::settings());
    let Some(dest) =
        super::editor_cmds::save_one(hwnd(h), &dir, tr(S::PlVideoFilter), "mp4", &name)
    else {
        return false;
    };
    let ok = dest == src || std::fs::copy(&src, &dest).is_ok();
    with(h, |w| {
        if ok {
            w.saved = true;
            w.name = dest
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
        } else {
            w.toast(tr(S::EdSaveFailed), false);
        }
    });
    ok
}

/// Copy: the file itself, as a file drop (paste into Explorer, chat, mail).
pub fn copy(h: isize) {
    let Some(p) = with(h, |w| w.current.clone()) else {
        return;
    };
    if !scripted() {
        media::put_files(hwnd(h), &[p.as_path()]);
    }
}

fn open_folder(h: isize) {
    let dir = crate::app::recordings_dir(&crate::app::settings());
    let _ = std::fs::create_dir_all(&dir);
    if !shell_exec(hwnd(h), &dir.display().to_string(), "") {
        with(h, |w| w.toast(tr(S::PlFolderFailed), false));
    }
}

/// Share sheet with the video file.
pub fn share(h: isize) {
    if scripted() {
        return;
    }
    let ok = (|| -> windows::core::Result<()> {
        use windows::ApplicationModel::DataTransfer::{
            DataRequestedEventArgs, DataTransferManager,
        };
        use windows::Foundation::TypedEventHandler;
        use windows::Storage::StorageFile;
        use windows::Win32::UI::Shell::IDataTransferManagerInterop;
        let p = with(h, |w| w.current.clone())
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let file_path = HSTRING::from(p.to_string_lossy().replace('/', "\\"));
        let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let dtm: DataTransferManager = unsafe { interop.GetForWindow(hwnd(h))? };
        if let Some(old) = with(h, |w| w.share_token.take()).flatten() {
            let _ = dtm.RemoveDataRequested(old);
        }
        let token = dtm.DataRequested(&TypedEventHandler::<
            DataTransferManager,
            DataRequestedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let data = args.Request()?.Data()?;
            let props = data.Properties()?;
            props.SetTitle(&HSTRING::from(tr(S::AppName)))?;
            props.SetDescription(&HSTRING::from(tr(S::PlShareDesc)))?;
            let file = StorageFile::GetFileFromPathAsync(&file_path)?.join()?;
            data.SetStorageItemsReadOnly(&StorageItems::of(file.cast()?)?)?;
            Ok(())
        }))?;
        with(h, |w| w.share_token = Some(token));
        unsafe { interop.ShowShareUIForWindow(hwnd(h)) }
    })();
    if let Err(e) = ok {
        crate::metrics::note("player_share_failed", &format!("{e:?}"));
    }
}

fn dialog_root(h: isize) -> Option<x::XamlRoot> {
    super::home::page(hwnd(h))?
        .cast::<x::IUIElement10>()
        .ok()?
        .XamlRoot()
        .ok()
}

fn show_dialog(
    h: isize,
    xaml: &str,
    setup: impl FnOnce(&x::ContentDialog),
    done: impl FnOnce(x::ContentDialogResult) + Send + 'static,
) -> windows::core::Result<()> {
    let d: x::ContentDialog = x::XamlReader::Load(xaml)?.cast()?;
    let root = dialog_root(h)
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    d.cast::<x::IUIElement10>()?.SetXamlRoot(&root)?;
    setup(&d);
    let done = std::sync::Mutex::new(Some(
        Box::new(done) as Box<dyn FnOnce(x::ContentDialogResult) + Send>
    ));
    d.ShowAsync()?.when(move |r| {
        let Ok(r) = r else { return };
        if let Some(f) = done.lock().ok().and_then(|mut f| f.take()) {
            super::run(move || f(r));
        }
    })?;
    Ok(())
}

fn gif_info(plan: &play::GifPlan) -> String {
    let secs = format!("{:.0}", plan.seconds().round().max(1.0));
    let (size, mb) = play::fmt_size(plan.estimate_bytes());
    format!(
        "{}, {}, {}",
        tr(S::PlGifSeconds).replace("{0}", &secs),
        tr(S::PlGifPixels)
            .replace("{0}", &plan.width.to_string())
            .replace("{1}", &plan.height.to_string()),
        tr(if mb { S::PlGifMb } else { S::PlGifKb }).replace("{0}", &size),
    )
}

fn plan_for(h: isize, q: Quality) -> Option<play::GifPlan> {
    with(h, |w| {
        play::gif_plan(Duration::ZERO, w.duration, w.width, w.height, q)
    })
}

/// Create GIF: quality dialog, the 30 s notice when needed, then export to
/// a chosen file or copy.
pub fn gif(h: isize) {
    if with(h, |w| w.busy).unwrap_or(true) {
        return;
    }
    with(h, |w| {
        let _ = w.player.Pause();
    });
    let quality = std::sync::Arc::new(std::sync::Mutex::new(Quality::High));
    let q2 = quality.clone();
    let shown = show_dialog(
        h,
        &px::gif_dialog(super::is_dark()),
        |d| {
            let Ok(fe) = d.cast::<x::FrameworkElement>() else {
                return;
            };
            let set = move |fe: &x::FrameworkElement, q: Quality| {
                if let (Some(t), Some(p)) = (find::<x::TextBlock>(fe, "PlGifSize"), plan_for(h, q))
                {
                    let _ = t.SetText(&gif_info(&p));
                }
            };
            set(&fe, Quality::High);
            for (name, q) in [("PlGifHigh", Quality::High), ("PlGifLow", Quality::Low)] {
                if let Some(rb) = find::<x::ToggleButton>(&fe, name) {
                    let (fe2, qs) = (fe.clone(), q2.clone());
                    let _ = rb
                        .Checked(move |_, _| {
                            if let Ok(mut g) = qs.lock() {
                                *g = q;
                            }
                            set(&fe2, q);
                        })
                        .map(|r| r.forget());
                }
            }
        },
        move |r| {
            let q = quality.lock().map(|g| *g).unwrap_or(Quality::High);
            let copy = match r {
                x::ContentDialogResult::Primary => false,
                x::ContentDialogResult::Secondary => true,
                _ => return,
            };
            gif_go(h, q, copy, false);
        },
    );
    if let Err(e) = shown {
        crate::metrics::note("player_gif_dialog_failed", &format!("{e:?}"));
    }
}

/// After the quality choice: warns about the 30 s cut once, asks where to
/// export, then runs the export on a worker.
fn gif_go(h: isize, q: Quality, copy: bool, warned: bool) {
    let Some(plan) = plan_for(h, q) else { return };
    if plan.cut && !warned {
        let xaml = px::notice(
            tr(S::PlGifTooLongTitle),
            tr(S::PlGifTooLongMsg),
            Some(tr(S::PlGifContinue)),
            tr(S::PlGifCancel),
            super::is_dark(),
        );
        let _ = show_dialog(
            h,
            &xaml,
            |_| {},
            move |r| {
                if r == x::ContentDialogResult::Primary {
                    gif_go(h, q, copy, true);
                }
            },
        );
        return;
    }
    let out = if copy {
        temp_dir().join(crate::app::timestamp_name("GIF", "gif"))
    } else {
        let Some(name) = with(h, |w| w.name.clone()) else {
            return;
        };
        let dir = crate::app::recordings_dir(&crate::app::settings());
        match super::editor_cmds::save_one(hwnd(h), &dir, tr(S::PlGifFilter), "gif", &name) {
            Some(p) => p,
            None => return,
        }
    };
    gif_export(h, plan, out, copy);
}

fn gif_export(h: isize, plan: play::GifPlan, out: PathBuf, copy: bool) {
    let Some(src) = with(h, |w| {
        w.busy = true;
        w.sync();
        w.toast(
            tr(if copy {
                S::PlGifCopying
            } else {
                S::PlGifExporting
            }),
            true,
        );
        w.current.clone()
    }) else {
        return;
    };
    std::thread::spawn(move || {
        let cut = temp_dir().join(crate::app::timestamp_name("GIF-src", "mp4"));
        let input = if plan.cut {
            media::trim(&src, &cut, plan.start, plan.end).map(|_| cut.clone())
        } else {
            Ok(src)
        };
        let ok = input
            .ok()
            .is_some_and(|i| crate::recorder::export_gif(&i, &out, plan.fps, plan.width).is_ok());
        let _ = std::fs::remove_file(&cut);
        super::run(move || {
            with(h, |w| {
                w.busy = false;
                w.sync();
                if ok {
                    if copy && !scripted() {
                        media::put_files(w.hwnd, &[out.as_path()]);
                    }
                    w.toast(tr(S::PlGifDone), false);
                } else {
                    w.vis("PlToast", false);
                }
            });
            if !ok {
                let xaml = px::notice(
                    tr(S::PlGifErrorTitle),
                    tr(S::PlGifErrorMsg),
                    None,
                    tr(S::PlGifGotIt),
                    super::is_dark(),
                );
                let _ = show_dialog(h, &xaml, |_| {}, |_| {});
            }
        });
    });
}

/// Test script for the player (hidden desktop): one command per line.
/// `play`, `pause`, `seek MS`, `trim`, `start MS`, `end MS`, `apply`,
/// `cancel`, `save PATH`, `gif PATH [low]`, `gif-dialog`, `key VK [ctrl]`,
/// `busy`, `note TEXT`, `state FILE`,
/// `wait MS`.
fn run_script(h: isize, path: &str) {
    let Ok(src) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<String> = src
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    run_lines(h, lines);
}

fn run_lines(h: isize, lines: Vec<String>) {
    let mut it = lines.into_iter();
    while let Some(l) = it.next() {
        let (cmd, arg) = l.split_once(' ').unwrap_or((l.as_str(), ""));
        let ms = || Duration::from_millis(arg.trim().parse().unwrap_or(0));
        match cmd {
            "wait" => {
                let rest: Vec<String> = it.collect();
                let d = ms();
                std::thread::spawn(move || {
                    std::thread::sleep(d);
                    super::run(move || run_lines(h, rest));
                });
                return;
            }
            "play" | "pause" => {
                with(h, |w| {
                    if w.playing() != (cmd == "play") {
                        w.toggle_play();
                    }
                });
            }
            "seek" => {
                with(h, |w| w.seek(ms()));
            }
            "trim" => {
                with(h, |w| w.start_trim());
            }
            "start" | "end" => {
                with(h, |w| {
                    let hd = if cmd == "start" {
                        Handle::Start
                    } else {
                        Handle::End
                    };
                    if let Some(t) = w.trim.as_mut() {
                        t.set(hd, ms());
                    }
                    w.last = None;
                });
            }
            "apply" => {
                with(h, |w| w.apply_trim());
            }
            "cancel" => {
                with(h, |w| w.cancel_trim());
            }
            "save" => {
                let dest = PathBuf::from(arg.trim());
                with(h, |w| {
                    if std::fs::copy(&w.current, &dest).is_ok() {
                        w.saved = true;
                    }
                });
            }
            "gif" => {
                let (p, q) = match arg.trim().rsplit_once(' ') {
                    Some((p, "low")) => (p, Quality::Low),
                    _ => (arg.trim(), Quality::High),
                };
                if let Some(plan) = plan_for(h, q) {
                    gif_export(h, plan, PathBuf::from(p), false);
                }
            }
            "gif-dialog" => gif(h),
            "key" => {
                // `key VK [ctrl]`, through the same handler as the page.
                let mut parts = arg.split_whitespace();
                let vk = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                on_key(h, vk, parts.next() == Some("ctrl"));
            }
            "busy" => {
                with(h, |w| {
                    w.busy = !w.busy;
                    w.sync();
                });
            }
            "note" => {
                with(h, |w| w.toast(arg.trim(), true));
            }
            "state" => {
                let line = with(h, |w| w.state_line()).unwrap_or_default();
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(arg.trim())
                    .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
            }
            _ => {}
        }
    }
}
