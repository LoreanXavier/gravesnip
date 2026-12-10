//! The main window: a command bar on top (new capture, snip/record switch,
//! capture mode, delay, text extractor, more) and, below it, either the
//! landing hint or the settings page.

use super::markup::{esc, find, glyph, load, on_click, set_visible, NS};
use crate::strings::{tr, S};
use gravesnip_xaml as x;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::HWND;
use windows_core::Interface;

const FONT: &str = "Segoe Fluent Icons,Segoe MDL2 Assets";

static MAIN: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    /// Every window built from this page (the main window and extra
    /// editor windows), keyed by HWND; the capture controls act on all.
    static ROOT: RefCell<Vec<(isize, x::FrameworkElement)>> = const { RefCell::new(Vec::new()) };
    static SETTINGS: RefCell<Option<x::FrameworkElement>> = const { RefCell::new(None) };
    static RECORD: Cell<bool> = const { Cell::new(false) };
    static MODE: Cell<usize> = const { Cell::new(0) };
    static DELAY: Cell<usize> = const { Cell::new(0) };
}

pub const MODES: [(&str, u32); 4] = [
    ("rectangle", 0xF407),
    ("window", 0xF7ED),
    ("fullscreen", 0xE740),
    ("freeform", 0xF408),
];
pub const DELAYS: [u32; 4] = [0, 3, 5, 10];

pub fn main_hwnd() -> HWND {
    HWND(MAIN.load(Ordering::SeqCst) as _)
}

fn mode_label(i: usize) -> &'static str {
    match i {
        0 => tr(S::ModeRectangle),
        1 => tr(S::ModeWindow),
        2 => tr(S::ModeFullscreen),
        _ => tr(S::ModeFreeform),
    }
}

fn delay_label(i: usize) -> String {
    match DELAYS[i] {
        0 => tr(S::NoDelay).to_string(),
        n => tr(S::DelaySeconds).replace("{0}", &n.to_string()),
    }
}

fn icon(cp: u32, size: u32) -> String {
    format!(
        r#"<FontIcon Glyph="{}" FontSize="{size}" FontFamily="{FONT}"/>"#,
        glyph(cp)
    )
}

fn tip(text: &str) -> String {
    format!(
        r#"ToolTipService.ToolTip="{0}" AutomationProperties.Name="{0}""#,
        esc(text)
    )
}

/// One half of the snip/record switch, a bordered 32 px tall segment like
/// the original's: the selected half gets a raised fill, a stronger border
/// and a short accent bar under the icon; the other a sunken fill. The
/// second half overlaps the first by its border (`overlap`).
fn segment(name: &str, cp: u32, selected: bool, tip: &str, width: u32, overlap: bool) -> String {
    let (on, off) = if selected {
        ("Visible", "Collapsed")
    } else {
        ("Collapsed", "Visible")
    };
    let margin = if overlap { "-1,0,0,0" } else { "0" };
    let z = selected as i32;
    format!(
        r#"<Button x:Name="{name}" Padding="0" Margin="{margin}" Canvas.ZIndex="{z}" Background="Transparent" BorderThickness="0" {tip}>
  <Grid Width="{width}" Height="32">
    <Border x:Name="{name}Off" Visibility="{off}" CornerRadius="4" BorderThickness="1" Background="{{ThemeResource ControlAltFillColorSecondaryBrush}}" BorderBrush="{{ThemeResource ControlStrokeColorDefaultBrush}}"/>
    <Border x:Name="{name}Sel" Visibility="{on}" CornerRadius="4" BorderThickness="1" Background="{{ThemeResource ControlFillColorDefaultBrush}}" BorderBrush="{{ThemeResource ControlStrongStrokeColorDisabledBrush}}"/>
    <FontIcon Glyph="{g}" FontSize="16" FontFamily="{FONT}" VerticalAlignment="Top" Margin="0,7,0,0"/>
    <Border x:Name="{name}Pill" Visibility="{on}" Width="16" Height="3" CornerRadius="1.5" VerticalAlignment="Bottom" Margin="0,0,0,1" Background="{{ThemeResource AccentFillColorDefaultBrush}}"/>
  </Grid>
</Button>"#,
        g = glyph(cp)
    )
}

fn page_xaml() -> String {
    let mode_items: String = (0..MODES.len())
        .map(|i| format!(r#"<MenuFlyoutItem x:Name="Mode{i}" Text="{}"><MenuFlyoutItem.Icon>{}</MenuFlyoutItem.Icon></MenuFlyoutItem>"#, esc(mode_label(i)), icon(MODES[i].1, 16)))
        .collect();
    let delay_items: String = (0..DELAYS.len())
        .map(|i| {
            format!(
                r#"<MenuFlyoutItem x:Name="Delay{i}" Text="{}"/>"#,
                esc(&delay_label(i))
            )
        })
        .collect();
    let subtle = r#"Background="Transparent" BorderThickness="0" Padding="0" Height="32" VerticalAlignment="Center""#;
    // The original's dots are 16 px wide: E712 at 20 px, 1 px lower.
    let more_icon = format!(
        r#"<FontIcon Glyph="{}" FontSize="20" FontFamily="{FONT}" Margin="0,2,0,0"/>"#,
        glyph(0xE712)
    );
    let subtle_res = r#"<Button.Resources><SolidColorBrush x:Key="ButtonBackgroundDisabled" Color="Transparent"/><SolidColorBrush x:Key="ButtonBorderBrushDisabled" Color="Transparent"/></Button.Resources>"#;
    format!(
        r#"<Grid {NS} x:Name="Shell" Background="Transparent">
<Grid.RowDefinitions><RowDefinition Height="48"/><RowDefinition Height="*"/></Grid.RowDefinitions>
<Border x:Name="TopLine" VerticalAlignment="Bottom" Height="1" Background="{{ThemeResource CardStrokeColorDefaultBrush}}" Visibility="Collapsed"/>
<Grid x:Name="TopBar">
  <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
  <StackPanel Orientation="Horizontal" Padding="16,0,0,0" Spacing="8" VerticalAlignment="Center">
    <Button x:Name="NewCapture" MinWidth="76" Height="32" Padding="11,0,11,2" {new_tip}>
      <StackPanel Orientation="Horizontal" Spacing="8"><FontIcon Glyph="{plus}" FontSize="16" FontFamily="{FONT}" Foreground="{{ThemeResource AccentFillColorDefaultBrush}}"/><TextBlock Text="{new}" VerticalAlignment="Center"/></StackPanel>
    </Button>
    <StackPanel Orientation="Horizontal" Margin="8,0,0,0" Height="32">
      {seg_snip}
      {seg_rec}
    </StackPanel>
    <Button x:Name="ModeButton" Width="43" Margin="10,0,0,0" {subtle} {mode_tip}>{subtle_res}
      <StackPanel Orientation="Horizontal" Spacing="5"><FontIcon x:Name="ModeIcon" Glyph="{rect}" FontSize="16" FontFamily="{FONT}"/><FontIcon Glyph="{chev}" FontSize="10" FontFamily="{FONT}"/></StackPanel>
      <Button.Flyout><MenuFlyout Placement="Bottom">{mode_items}</MenuFlyout></Button.Flyout>
    </Button>
    <Button x:Name="DelayButton" Width="43" Margin="5,0,0,0" {subtle} {delay_tip}>{subtle_res}
      <StackPanel Orientation="Horizontal" Spacing="5">
        <Grid Width="16" Height="16"><FontIcon x:Name="DelayIcon" Glyph="{clock}" FontSize="16" FontFamily="{FONT}"/><Line x:Name="DelaySlash" X1="0" Y1="0" X2="16" Y2="16" StrokeThickness="1" Stroke="{{Binding Foreground, ElementName=DelayIcon}}"/><Line x:Name="DelaySlashOff" Visibility="Collapsed" X1="0" Y1="0" X2="16" Y2="16" StrokeThickness="1" Stroke="{{ThemeResource TextFillColorDisabledBrush}}"/></Grid>
        <FontIcon Glyph="{chev}" FontSize="10" FontFamily="{FONT}"/></StackPanel>
      <Button.Flyout><MenuFlyout Placement="Bottom">{delay_items}</MenuFlyout></Button.Flyout>
    </Button>
    <Border x:Name="TextSep" Width="1" Height="24" Margin="3,0,0,0" Background="{{ThemeResource DividerStrokeColorDefaultBrush}}"/>
    <Button x:Name="TextExtractor" Width="36" Margin="-2,0,0,0" {subtle} {text_tip}><Grid><FontIcon Glyph="{scan}" FontSize="16" FontFamily="{FONT}"/><FontIcon Glyph="{lines}" FontSize="8" FontFamily="{FONT}"/></Grid></Button>
  </StackPanel>
  <Grid x:Name="EditorMiddle" Grid.Column="1"/>
  <Grid x:Name="PlayerMiddle" Grid.Column="1" HorizontalAlignment="Center" Visibility="Collapsed"/>
  <StackPanel Grid.Column="2" Orientation="Horizontal" HorizontalAlignment="Right">
  <Grid x:Name="EditorRight"/>
  <Grid x:Name="PlayerRight" Visibility="Collapsed"/>
  <Button x:Name="More" Width="40" Margin="0,0,6,0" {subtle} {more_tip}>
    {more}
    <Button.Flyout><MenuFlyout Placement="BottomEdgeAlignedRight">
      <MenuFlyoutItem x:Name="OpenFile" Text="{open}"><MenuFlyoutItem.Icon>{openi}</MenuFlyoutItem.Icon><MenuFlyoutItem.KeyboardAccelerators><KeyboardAccelerator Modifiers="Control" Key="O"/></MenuFlyoutItem.KeyboardAccelerators></MenuFlyoutItem>
      <MenuFlyoutItem x:Name="OpenSettings" Text="{settings}"><MenuFlyoutItem.Icon>{gear}</MenuFlyoutItem.Icon></MenuFlyoutItem>
    </MenuFlyout></Button.Flyout>
  </Button>
  </StackPanel>
</Grid>
<Grid x:Name="Landing" Grid.Row="1" Background="{{ThemeResource LayerFillColorDefaultBrush}}" BorderThickness="0,1,0,0" BorderBrush="{{ThemeResource DividerStrokeColorDefaultBrush}}"/>
<Grid x:Name="EditorBody" Grid.Row="1" Visibility="Collapsed"/>
<Grid x:Name="PlayerBody" Grid.Row="1" Visibility="Collapsed"/>
<Grid x:Name="SettingsHost" Grid.Row="0" Grid.RowSpan="2" Visibility="Collapsed"/>
</Grid>"#,
        new_tip = tip(tr(S::NewTip)),
        plus = glyph(0xE710),
        new = esc(tr(S::New)),
        seg_snip = segment("KindSnip", 0xE722, true, &tip(tr(S::SnipMode)), 39, false),
        seg_rec = segment(
            "KindRecord",
            0xE714,
            false,
            &tip(tr(S::RecordMode)),
            38,
            true
        ),
        mode_tip = tip(tr(S::SnippingMode)),
        rect = glyph(MODES[0].1),
        chev = glyph(0xE70D),
        delay_tip = tip(tr(S::Delay)),
        clock = glyph(0xE916),
        text_tip = tip(tr(S::TextExtractor)),
        scan = glyph(0xF1A2),
        lines = glyph(0xEA37),
        more_tip = tip(tr(S::MoreOptions)),
        more = more_icon,
        open = esc(tr(S::OpenFile)),
        openi = icon(0xE8E5, 16),
        settings = esc(tr(S::Settings)),
        gear = icon(0xE713, 16),
    )
}

/// The landing hint: "Press ⊞ + Shift + S to start a snip", keys in bold.
fn set_hint(root: &x::FrameworkElement) {
    let rec = RECORD.with(|r| r.get());
    let key = if rec { "R" } else { "S" };
    let (press, rest) = (
        tr(S::Press),
        tr(if rec {
            S::PressToRecord
        } else {
            S::PressToSnip
        }),
    );
    // Built as text so the bold runs come out of XAML, not code.
    // The Windows key is drawn as four squares in the text colour.
    let logo = r#"<Grid Width="10.5" Height="10.5" Margin="3.5,0,1.5,0" VerticalAlignment="Center"><Grid.ColumnDefinitions><ColumnDefinition/><ColumnDefinition/></Grid.ColumnDefinitions><Grid.RowDefinitions><RowDefinition/><RowDefinition/></Grid.RowDefinitions><Rectangle Margin="0,0,0.25,0.25" Fill="{ThemeResource TextFillColorPrimaryBrush}"/><Rectangle Grid.Column="1" Margin="0.25,0,0,0.25" Fill="{ThemeResource TextFillColorPrimaryBrush}"/><Rectangle Grid.Row="1" Margin="0,0.25,0.25,0" Fill="{ThemeResource TextFillColorPrimaryBrush}"/><Rectangle Grid.Row="1" Grid.Column="1" Margin="0.25,0.25,0,0" Fill="{ThemeResource TextFillColorPrimaryBrush}"/></Grid>"#;
    let xaml = format!(
        r#"<StackPanel {NS} Orientation="Horizontal" HorizontalAlignment="Center" VerticalAlignment="Center" Margin="0,0,0,30"><TextBlock FontSize="14" Text="{p}"/>{logo}<TextBlock FontSize="14" FontWeight="SemiBold" Text=" + Shift + {key}"/><TextBlock FontSize="14" Text=" {rest}"/></StackPanel>"#,
        p = esc(press),
        rest = esc(rest)
    );
    if let (Ok(new), Some(parent)) = (load(&xaml), find::<x::Panel>(root, "Landing")) {
        if let Ok(children) = parent.Children() {
            let _ = children.Clear();
            if let Ok(e) = new.cast::<x::UIElement>() {
                let _ = children.Append(&e);
            }
        }
    }
}

fn set_kind(record: bool) {
    RECORD.with(|r| r.set(record));
    with_root(|root| {
        for (n, on) in [("KindSnip", !record), ("KindRecord", record)] {
            set_visible(root, &format!("{n}Sel"), on);
            set_visible(root, &format!("{n}Off"), !on);
            // The selected half draws its border over the other's.
            if let Some(b) = find::<x::UIElement>(root, n) {
                let _ = x::Canvas::SetZIndex(&b, on as i32);
            }
            set_visible(root, &format!("{n}Pill"), on);
        }
        // The delay applies to snips only; the original keeps the mode
        // dropdown enabled in record mode.
        if let Some(c) = find::<x::Control>(root, "DelayButton") {
            let _ = c.SetIsEnabled(!record);
        }
        set_slash(root);
        set_hint(root);
    });
}

/// The slash over the delay icon means "no delay". A shape does not take
/// the button's disabled colour, so a second, disabled-coloured slash
/// stands in while the button is off (record mode).
fn set_slash(root: &x::FrameworkElement) {
    let none = DELAYS[DELAY.with(|d| d.get())] == 0;
    let off = RECORD.with(|r| r.get());
    set_visible(root, "DelaySlash", none && !off);
    set_visible(root, "DelaySlashOff", none && off);
}

fn with_root(f: impl Fn(&x::FrameworkElement)) {
    let roots: Vec<x::FrameworkElement> =
        ROOT.with(|r| r.borrow().iter().map(|(_, e)| e.clone()).collect());
    for root in &roots {
        f(root);
    }
}

fn with_main(f: impl FnOnce(&x::FrameworkElement)) {
    if let Some(root) = page(main_hwnd()) {
        f(&root);
    }
}

/// The page of a window built here (main or extra editor window).
pub fn page(hwnd: HWND) -> Option<x::FrameworkElement> {
    ROOT.with(|r| {
        r.borrow()
            .iter()
            .find(|(h, _)| *h == hwnd.0 as isize)
            .map(|(_, e)| e.clone())
    })
}

/// Makes sure the main window exists; returns it.
pub fn main_window() -> Option<HWND> {
    ensure_window().then(main_hwnd)
}

/// Another window with the same top bar, for "Multiple windows".
pub fn new_window() -> Option<HWND> {
    let root = build().ok()?;
    super::set_theme(&root, super::is_dark());
    let el = root.cast::<x::UIElement>().ok()?;
    let h = super::create_window(tr(S::AppName), &el, (1100, 720), (500, 360)).ok()?;
    ROOT.with(|r| r.borrow_mut().push((h.0 as isize, root)));
    Some(h)
}

/// Removes a window's page when the window goes away.
pub fn forget(hwnd: HWND) {
    ROOT.with(|r| r.borrow_mut().retain(|(h, _)| *h != hwnd.0 as isize));
    if hwnd == main_hwnd() {
        MAIN.store(0, Ordering::SeqCst);
        SETTINGS.with(|r| *r.borrow_mut() = None);
    }
}

/// What a window's content area shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Landing,
    Editor,
    Player,
}

/// The view for what a window holds: a recording, an image, or nothing.
pub fn content_view(hwnd: HWND) -> View {
    if super::player::has_video(hwnd) {
        View::Player
    } else if super::editor::has_doc(hwnd) {
        View::Editor
    } else {
        View::Landing
    }
}

/// Switches a window between the landing hint, the editor and the
/// recording player.
pub fn show_view(hwnd: HWND, v: View) {
    if let Some(root) = page(hwnd) {
        let (ed, pl) = (v == View::Editor, v == View::Player);
        set_visible(&root, "SettingsHost", false);
        set_visible(&root, "TopBar", true);
        set_visible(&root, "Landing", v == View::Landing);
        set_visible(&root, "TopLine", v != View::Landing);
        set_visible(&root, "EditorBody", ed);
        set_visible(&root, "EditorMiddle", ed);
        set_visible(&root, "EditorRight", ed);
        set_visible(&root, "PlayerBody", pl);
        set_visible(&root, "PlayerMiddle", pl);
        set_visible(&root, "PlayerRight", pl);
        set_visible(&root, "More", v == View::Landing);
        // The editor's own Scan text replaces the text extractor button.
        set_visible(&root, "TextSep", !ed);
        set_visible(&root, "TextExtractor", !ed);
    }
}

/// Switches a window between the landing hint and the editor.
pub fn show_editor(hwnd: HWND, on: bool) {
    show_view(hwnd, if on { View::Editor } else { View::Landing });
}

/// Opens the settings page in the main window (from any window).
pub fn settings_from(_hwnd: HWND) {
    open_settings();
}

pub(super) fn new_capture() {
    if RECORD.with(|r| r.get()) {
        crate::app::post(vec!["--record".into()]);
    } else {
        let mode = MODES[MODE.with(|m| m.get())].0;
        let delay = DELAYS[DELAY.with(|d| d.get())];
        crate::app::post(vec!["--snip".into(), mode.into(), delay.to_string()]);
    }
}

fn build() -> windows_core::Result<x::FrameworkElement> {
    let root = load(&page_xaml())?;
    let s = crate::app::settings();
    let m = MODES
        .iter()
        .position(|(n, _)| Some(*n) == s.last_mode.as_deref())
        .unwrap_or(0);
    MODE.with(|c| c.set(m));
    if let Some(i) = find::<x::FontIcon>(&root, "ModeIcon") {
        let _ = i.SetGlyph(&char::from_u32(MODES[m].1).unwrap().to_string());
    }
    on_click(&root, "NewCapture", new_capture);
    on_click(&root, "KindSnip", || set_kind(false));
    on_click(&root, "KindRecord", || set_kind(true));
    for (i, _) in MODES.iter().enumerate() {
        on_click(&root, &format!("Mode{i}"), move || {
            MODE.with(|c| c.set(i));
            with_root(|root| {
                if let Some(ic) = find::<x::FontIcon>(root, "ModeIcon") {
                    let _ = ic.SetGlyph(&char::from_u32(MODES[i].1).unwrap().to_string());
                }
            });
        });
    }
    for i in 0..DELAYS.len() {
        on_click(&root, &format!("Delay{i}"), move || {
            DELAY.with(|c| c.set(i));
            with_root(set_slash);
        });
    }
    on_click(&root, "TextExtractor", || {
        crate::app::post(vec!["--text".into()])
    });
    on_click(&root, "OpenSettings", show_settings);
    // Ctrl+V on the landing page opens the clipboard image in the editor
    // (the editor handles it itself once it shows an image).
    if let Ok(el) = root.cast::<x::UIElement>() {
        let _ = el
            .KeyDown(|s, a| {
                let (Some(s), Some(a)) = (s.as_ref(), a.as_ref()) else {
                    return;
                };
                let ctrl =
                    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x11) < 0 };
                let k = a.Key().map(|k| k.0).unwrap_or(0);
                let me = s.cast::<windows_core::IUnknown>().ok();
                let Some(h) = ROOT.with(|r| {
                    r.borrow()
                        .iter()
                        .find(|(_, e)| e.cast::<windows_core::IUnknown>().ok() == me)
                        .map(|(h, _)| *h)
                }) else {
                    return;
                };
                let hwnd = HWND(h as _);
                if content_view(hwnd) == View::Player && settings_hidden(hwnd) {
                    if super::player::on_key(h, k, ctrl) {
                        let _ = a.SetHandled(true);
                    }
                    return;
                }
                if !ctrl || k != 86 {
                    return;
                }
                if !super::editor::has_content(hwnd) && super::editor::paste(hwnd) {
                    let _ = a.SetHandled(true);
                }
            })
            .map(|r| r.forget());
    }
    on_click(&root, "OpenFile", || {
        if let Some(p) = crate::dialogs::pick_image(main_hwnd()) {
            crate::editor::open_file(&p);
        }
    });
    set_hint(&root);
    Ok(root)
}

fn ensure_window() -> bool {
    if MAIN.load(Ordering::SeqCst) != 0 {
        return true;
    }
    let root = match build() {
        Ok(r) => r,
        Err(e) => {
            crate::metrics::note("home_build_failed", &format!("{e:?}"));
            return false;
        }
    };
    super::set_theme(&root, super::is_dark());
    let Ok(el) = root.cast::<x::UIElement>() else {
        return false;
    };
    match super::create_window(tr(S::AppName), &el, (1100, 720), (500, 360)) {
        Ok(h) => {
            MAIN.store(h.0 as isize, Ordering::SeqCst);
            ROOT.with(|r| r.borrow_mut().push((h.0 as isize, root)));
            super::on_close(h, move || {
                if !super::editor::confirm_close(h) {
                    return false;
                }
                forget(h);
                true
            });
            true
        }
        Err(e) => {
            crate::metrics::note("home_window_failed", &format!("{e:?}"));
            false
        }
    }
}

pub fn open() {
    if ensure_window() {
        show_home();
        // Test hook (parity captures): start in the record half of the switch.
        if std::env::var("GRAVESNIP_TEST_HOME").as_deref() == Ok("record") {
            set_kind(true);
        }
        super::show(main_hwnd());
    }
}

pub fn open_settings() {
    if ensure_window() {
        show_settings();
        super::show(main_hwnd());
    }
}

fn show_home() {
    show_view(main_hwnd(), content_view(main_hwnd()));
}

/// The settings page is not covering the window.
fn settings_hidden(hwnd: HWND) -> bool {
    page(hwnd)
        .and_then(|r| find::<x::UIElement>(&r, "SettingsHost"))
        .and_then(|e| e.Visibility().ok())
        .is_none_or(|v| v == x::Visibility::Collapsed)
}

fn show_settings() {
    let have = SETTINGS.with(|s| s.borrow().is_some());
    if !have {
        match super::settings::build(show_home) {
            Ok(page) => {
                with_main(|root| {
                    if let (Some(host), Ok(el)) = (
                        find::<x::Panel>(root, "SettingsHost"),
                        page.cast::<x::UIElement>(),
                    ) {
                        if let Ok(c) = host.Children() {
                            let _ = c.Append(&el);
                        }
                    }
                });
                SETTINGS.with(|s| *s.borrow_mut() = Some(page));
            }
            Err(e) => {
                crate::metrics::note("settings_build_failed", &format!("{e:?}"));
                return;
            }
        }
    } else {
        refresh_settings();
    }
    with_main(|root| {
        set_visible(root, "TopBar", false);
        set_visible(root, "TopLine", false);
        set_visible(root, "Landing", false);
        set_visible(root, "EditorBody", false);
        set_visible(root, "PlayerBody", false);
        set_visible(root, "SettingsHost", true);
    });
    super::player::pause(main_hwnd());
}

/// Re-reads settings into the open settings page, if any.
pub fn refresh_settings() {
    SETTINGS.with(|s| {
        if let Some(p) = s.borrow().as_ref() {
            super::settings::refresh(p);
        }
    });
}
