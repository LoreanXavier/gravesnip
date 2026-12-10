//! The one window about Win+Shift+S: at the end of setup, on first run and
//! after the default was lost. One button opens Windows' own "Select a
//! default app" dialog (see `defaults`); the window then shows whether it
//! worked, with a retry and the Settings fallback.

use super::markup::{glyph, load, on_click, set_enabled, set_text, set_visible, NS};
use crate::defaults::{self, Outcome};
use crate::strings::{tr, S};
use gravesnip_xaml as x;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows_core::Interface;

/// Why the window is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// End of setup (`--setup-done`); `updated` when a version was
    /// installed before.
    Setup {
        updated: bool,
    },
    FirstRun,
    /// The detector saw the default go to another app.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ask,
    /// Windows' dialog is open.
    Working,
    Done,
    NotYet,
    /// The dialog could not be opened; Settings was.
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Pick,
    Close,
    NotNow,
    NeverAsk,
    OpenSettings,
    CheckAgain,
}

/// What the window shows for a context and state. Pure, unit tested.
#[derive(Debug, PartialEq, Eq)]
pub struct View {
    pub title: S,
    pub body: S,
    pub steps: Option<S>,
    pub buttons: Vec<(S, Action)>,
    /// The first button waits (Windows' dialog is open).
    pub busy: bool,
}

pub fn view(ctx: Context, st: State) -> View {
    let ctx_title = match ctx {
        Context::Setup { updated: false } => S::HandlerInstalled,
        Context::Setup { updated: true } => S::HandlerUpdated,
        Context::FirstRun => S::HandlerFirstRun,
        Context::Lost => S::HandlerLostTitle,
    };
    let ask_body = if ctx == Context::Lost {
        S::HandlerLostBody
    } else {
        S::HandlerAskBody
    };
    match st {
        State::Ask => {
            let mut buttons = vec![(S::HandlerMakeDefault, Action::Pick)];
            buttons.push((S::HandlerNotNow, Action::NotNow));
            if ctx == Context::Lost {
                buttons.push((S::HandlerNeverAsk, Action::NeverAsk));
            }
            View {
                title: ctx_title,
                body: ask_body,
                steps: Some(S::HandlerAskSteps),
                buttons,
                busy: false,
            }
        }
        // Close stays available: if Windows' dialog was closed some other
        // way (or never came up), the window is not stuck.
        State::Working => View {
            title: ctx_title,
            body: S::HandlerWorking,
            steps: None,
            buttons: vec![
                (S::HandlerMakeDefault, Action::Pick),
                (S::HandlerClose, Action::Close),
            ],
            busy: true,
        },
        // At the end of setup the title says it is installed.
        State::Done if matches!(ctx, Context::Setup { .. }) => View {
            title: ctx_title,
            body: S::HandlerDoneTitle,
            steps: Some(S::HandlerDoneBody),
            buttons: vec![(S::HandlerClose, Action::Close)],
            busy: false,
        },
        State::Done => View {
            title: S::HandlerDoneTitle,
            body: S::HandlerDoneBody,
            steps: None,
            buttons: vec![(S::HandlerClose, Action::Close)],
            busy: false,
        },
        State::NotYet => View {
            title: S::HandlerNotYetTitle,
            body: S::HandlerNotYetBody,
            steps: None,
            buttons: vec![
                (S::HandlerTryAgain, Action::Pick),
                (S::HandlerOpenSettings, Action::OpenSettings),
                (S::HandlerClose, Action::Close),
            ],
            busy: false,
        },
        State::Fallback => View {
            title: S::HandlerNotYetTitle,
            body: S::HandlerFallbackBody,
            steps: None,
            buttons: vec![
                (S::HandlerCheckAgain, Action::CheckAgain),
                (S::HandlerClose, Action::Close),
            ],
            busy: false,
        },
    }
}

/// The state after the picker returned.
pub fn after_picker(o: Outcome) -> State {
    match o {
        Outcome::Set => State::Done,
        Outcome::NotSet | Outcome::Suppressed => State::NotYet,
        Outcome::Fallback => State::Fallback,
    }
}

static WIN: AtomicIsize = AtomicIsize::new(0);
/// Bumped on every state change; a poller stops when it is stale.
static GEN: AtomicU32 = AtomicU32::new(0);

/// The open window: its root, context, state and the buttons' actions.
type Current = (x::FrameworkElement, Context, State, Vec<Action>);

thread_local! {
    static CUR: RefCell<Option<Current>> =
        const { RefCell::new(None) };
}

const BUTTONS: [&str; 3] = ["B0", "B1", "B2"];

/// Laid out to fit down to the window's minimum size (MIN_SIZE) in both
/// languages: the title wraps next to its icon, the text scrolls if it
/// must, and the first button takes what width is left and wraps its
/// label, so no label is cut off.
fn xaml() -> String {
    let buttons: String = BUTTONS
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (style, place) = if i == 0 {
                (
                    r#" Style="{ThemeResource AccentButtonStyle}""#,
                    r#" HorizontalAlignment="Right""#.to_string(),
                )
            } else {
                ("", format!(r#" Grid.Column="{i}" Margin="8,0,0,0""#))
            };
            format!(
                r#"<Button x:Name="{n}" MinWidth="100" MinHeight="32" VerticalAlignment="Stretch"{style}{place}><TextBlock x:Name="{n}Text" TextWrapping="Wrap" TextAlignment="Center"/></Button>"#
            )
        })
        .collect();
    format!(
        r#"<Grid {NS} Background="Transparent" Padding="24,20,24,24">
<Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
<Grid ColumnSpacing="12">
  <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
  <FontIcon Glyph="{icon}" FontSize="24" VerticalAlignment="Top" Margin="0,2,0,0" FontFamily="Segoe Fluent Icons,Segoe MDL2 Assets" Foreground="{{ThemeResource AccentTextFillColorPrimaryBrush}}"/>
  <TextBlock x:Name="Title" Grid.Column="1" FontSize="20" FontWeight="SemiBold" TextWrapping="Wrap"/>
</Grid>
<ScrollViewer Grid.Row="1" Margin="0,16,0,16" VerticalScrollBarVisibility="Auto">
<StackPanel Spacing="12">
  <TextBlock x:Name="Body" TextWrapping="Wrap" FontSize="14"/>
  <TextBlock x:Name="Steps" TextWrapping="Wrap" FontSize="14" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}"/>
  <muxc:ProgressRing x:Name="Ring" IsActive="True" Width="24" Height="24" HorizontalAlignment="Left"/>
</StackPanel>
</ScrollViewer>
<Grid Grid.Row="2">
  <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
  {buttons}
</Grid>
</Grid>"#,
        icon = glyph(0xF407),
    )
}

/// The window's default and minimum size.
const SIZE: (i32, i32) = (540, 320);
const MIN_SIZE: (i32, i32) = (440, 320);

fn apply(root: &x::FrameworkElement, ctx: Context, st: State) -> Vec<Action> {
    let v = view(ctx, st);
    set_text(root, "Title", tr(v.title));
    set_text(root, "Body", tr(v.body));
    set_text(root, "Steps", v.steps.map(tr).unwrap_or(""));
    set_visible(root, "Steps", v.steps.is_some());
    set_visible(root, "Ring", v.busy);
    for (i, n) in BUTTONS.iter().enumerate() {
        match v.buttons.get(i) {
            Some((label, _)) => {
                set_text(root, &format!("{n}Text"), tr(*label));
                set_visible(root, n, true);
                set_enabled(root, n, !(v.busy && i == 0));
            }
            None => set_visible(root, n, false),
        }
    }
    v.buttons.iter().map(|(_, a)| *a).collect()
}

fn set_state(st: State) {
    GEN.fetch_add(1, Ordering::SeqCst);
    CUR.with(|c| {
        if let Some((root, ctx, s, acts)) = c.borrow_mut().as_mut() {
            *s = st;
            *acts = apply(root, *ctx, st);
        }
    });
    if matches!(st, State::Working | State::NotYet | State::Fallback) {
        poll();
    }
    if st == State::Done {
        crate::app::handler_became_default();
    }
}

/// While Windows' dialog or Settings may still be open, looks once a
/// second (for two minutes) and switches to Done as soon as the choice
/// lands, however the dialog behaves.
fn poll() {
    let gen = GEN.load(Ordering::SeqCst);
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        for _ in 0..120 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            if crate::registration::is_default_handler() {
                super::run(move || {
                    if GEN.load(Ordering::SeqCst) == gen {
                        set_state(State::Done);
                    }
                });
                return;
            }
        }
    });
}

/// Windows' dialog is open (one at a time, from this window or the
/// notification's Fix).
static PICKING: AtomicBool = AtomicBool::new(false);

fn pick() {
    if PICKING.swap(true, Ordering::SeqCst) {
        return;
    }
    set_state(State::Working);
    let parent = HWND(WIN.load(Ordering::SeqCst) as _);
    let h = parent.0 as isize;
    std::thread::spawn(move || {
        let o = defaults::open_picker(HWND(h as _));
        PICKING.store(false, Ordering::SeqCst);
        crate::metrics::note("handler_picker_outcome", &format!("{o:?}"));
        super::run(move || {
            // The poll may already have seen the choice land.
            let done = CUR.with(|c| {
                c.borrow()
                    .as_ref()
                    .is_some_and(|(_, _, s, _)| *s == State::Done)
            });
            if !done {
                set_state(after_picker(o));
            }
        });
    });
}

fn close() {
    let h = WIN.swap(0, Ordering::SeqCst);
    GEN.fetch_add(1, Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn act(i: usize) {
    let a = CUR.with(|c| {
        c.borrow()
            .as_ref()
            .and_then(|(_, _, _, acts)| acts.get(i).copied())
    });
    match a {
        Some(Action::Pick) => pick(),
        Some(Action::Close) => close(),
        Some(Action::NotNow) => {
            crate::app::update_settings(|s| s.handler_prompt_done = true);
            close();
        }
        Some(Action::NeverAsk) => {
            crate::app::update_settings(|s| {
                s.handler_prompt_done = true;
                s.handler_never_ask = true;
            });
            close();
        }
        Some(Action::OpenSettings) => {
            crate::registration::open_default_apps_page();
            set_state(State::Fallback);
        }
        Some(Action::CheckAgain) => {
            if crate::registration::is_default_handler() {
                set_state(State::Done);
            } else {
                set_state(State::Fallback);
            }
        }
        None => {}
    }
}

pub fn is_open() -> bool {
    WIN.load(Ordering::SeqCst) != 0
}

/// Test hook for offscreen renders: GRAVESNIP_TEST_HANDLER_STATE=ask|
/// working|done|notyet|fallback shows that state without doing anything.
fn test_state() -> Option<State> {
    match std::env::var("GRAVESNIP_TEST_HANDLER_STATE").ok()?.as_str() {
        "ask" => Some(State::Ask),
        "working" => Some(State::Working),
        "done" => Some(State::Done),
        "notyet" => Some(State::NotYet),
        "fallback" => Some(State::Fallback),
        _ => None,
    }
}

/// Opens (or refocuses) the window. `start` goes straight to Windows'
/// dialog (the notification's Fix). XAML thread.
pub fn open(ctx: Context, start: bool) {
    if is_open() {
        let h = HWND(WIN.load(Ordering::SeqCst) as _);
        super::show(h);
        if start {
            pick();
        }
        return;
    }
    let Ok(root) = load(&xaml()) else { return };
    super::set_theme(&root, super::is_dark());
    for (i, n) in BUTTONS.iter().enumerate() {
        on_click(&root, n, move || act(i));
    }
    let initial = test_state().unwrap_or(if crate::registration::is_default_handler() && !start {
        State::Done
    } else {
        State::Ask
    });
    let acts = apply(&root, ctx, initial);
    let Ok(el) = root.cast::<x::UIElement>() else {
        return;
    };
    CUR.with(|c| *c.borrow_mut() = Some((root, ctx, initial, acts)));
    if let Ok(h) = super::create_window(tr(S::AppName), &el, SIZE, MIN_SIZE) {
        WIN.store(h.0 as isize, Ordering::SeqCst);
        super::on_close(h, || {
            WIN.store(0, Ordering::SeqCst);
            GEN.fetch_add(1, Ordering::SeqCst);
            true
        });
        super::show(h);
        if start && test_state().is_none() {
            pick();
        }
    }
}

/// First run: shown once, if Win+Shift+S does not open gravesnip yet.
pub fn maybe_show_first_run() {
    let s = crate::app::settings();
    if s.handler_prompt_done || crate::registration::is_default_handler() || is_open() {
        return;
    }
    open(Context::FirstRun, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_a_way_out_and_the_right_first_button() {
        for ctx in [
            Context::Setup { updated: false },
            Context::Setup { updated: true },
            Context::FirstRun,
            Context::Lost,
        ] {
            for st in [
                State::Ask,
                State::Working,
                State::Done,
                State::NotYet,
                State::Fallback,
            ] {
                let v = view(ctx, st);
                assert!(!v.buttons.is_empty() && v.buttons.len() <= BUTTONS.len());
                // Every state has a way to close, Working too.
                assert!(
                    v.buttons
                        .iter()
                        .any(|(_, a)| matches!(a, Action::Close | Action::NotNow)),
                    "{ctx:?} {st:?}"
                );
            }
            assert_eq!(view(ctx, State::Ask).buttons[0].1, Action::Pick);
            assert_eq!(view(ctx, State::NotYet).buttons[0].1, Action::Pick);
            assert!(view(ctx, State::NotYet)
                .buttons
                .iter()
                .any(|(_, a)| *a == Action::OpenSettings));
        }
        assert!(view(Context::Lost, State::Ask)
            .buttons
            .iter()
            .any(|(_, a)| *a == Action::NeverAsk));
        assert!(!view(Context::FirstRun, State::Ask)
            .buttons
            .iter()
            .any(|(_, a)| *a == Action::NeverAsk));
        assert_eq!(
            view(Context::Setup { updated: true }, State::Done).title,
            S::HandlerUpdated
        );
    }

    #[test]
    fn picker_outcomes() {
        assert_eq!(after_picker(Outcome::Set), State::Done);
        assert_eq!(after_picker(Outcome::NotSet), State::NotYet);
        assert_eq!(after_picker(Outcome::Fallback), State::Fallback);
        assert_eq!(after_picker(Outcome::Suppressed), State::NotYet);
    }
}
