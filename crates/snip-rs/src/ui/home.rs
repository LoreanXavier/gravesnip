//! The main window: a command bar on top (new capture, snip/record switch,
//! capture mode, delay, text extractor, more) and, below it, either the
//! landing hint or the settings page.

use super::markup::{esc, find, glyph, load, on_click, set_visible, NS};
use crate::strings::{tr, S};
use snip_xaml as x;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::HWND;
use windows_core::Interface;

const FONT: &str = "Segoe Fluent Icons,Segoe MDL2 Assets";

static MAIN: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static ROOT: RefCell<Option<x::FrameworkElement>> = const { RefCell::new(None) };
    static SETTINGS: RefCell<Option<x::FrameworkElement>> = const { RefCell::new(None) };
    static RECORD: Cell<bool> = const { Cell::new(false) };
    static MODE: Cell<usize> = const { Cell::new(0) };
    static DELAY: Cell<usize> = const { Cell::new(0) };
}

pub const MODES: [(&str, u32); 4] = [("rectangle", 0xF407), ("window", 0xF7ED), ("fullscreen", 0xE740), ("freeform", 0xF408)];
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
    format!(r#"<FontIcon Glyph="{}" FontSize="{size}" FontFamily="{FONT}"/>"#, glyph(cp))
}

fn tip(text: &str) -> String {
    format!(r#"ToolTipService.ToolTip="{0}" AutomationProperties.Name="{0}""#, esc(text))
}

fn page_xaml() -> String {
    let mode_items: String = (0..MODES.len())
        .map(|i| format!(r#"<MenuFlyoutItem x:Name="Mode{i}" Text="{}"><MenuFlyoutItem.Icon>{}</MenuFlyoutItem.Icon></MenuFlyoutItem>"#, esc(mode_label(i)), icon(MODES[i].1, 16)))
        .collect();
    let delay_items: String = (0..DELAYS.len()).map(|i| format!(r#"<MenuFlyoutItem x:Name="Delay{i}" Text="{}"/>"#, esc(&delay_label(i)))).collect();
    let subtle = r#"Background="Transparent" BorderThickness="0" Padding="0" Height="32" VerticalAlignment="Center""#;
    format!(
        r#"<Grid {NS} x:Name="Shell" Background="Transparent">
<Grid.RowDefinitions><RowDefinition Height="48"/><RowDefinition Height="*"/></Grid.RowDefinitions>
<Grid x:Name="TopBar" BorderThickness="0,0,0,1" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}">
  <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
  <StackPanel Orientation="Horizontal" Padding="16,0,0,0" Spacing="8" VerticalAlignment="Center">
    <Button x:Name="NewCapture" MinWidth="76" Height="32" Padding="11,0,12,0" {new_tip}>
      <StackPanel Orientation="Horizontal" Spacing="8"><FontIcon Glyph="{plus}" FontSize="16" FontFamily="{FONT}" Foreground="{{ThemeResource AccentTextFillColorPrimaryBrush}}"/><TextBlock Text="{new}" VerticalAlignment="Center"/></StackPanel>
    </Button>
    <Border CornerRadius="4" BorderThickness="1" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}" Margin="8,0,0,0" Height="32">
      <StackPanel Orientation="Horizontal">
        <ToggleButton x:Name="KindSnip" Width="36" Height="30" Padding="0" BorderThickness="0" IsChecked="True" {snip_tip}>{cam}</ToggleButton>
        <ToggleButton x:Name="KindRecord" Width="36" Height="30" Padding="0" BorderThickness="0" {rec_tip}>{vid}</ToggleButton>
      </StackPanel>
    </Border>
    <Button x:Name="ModeButton" Width="48" Margin="16,0,0,0" {subtle} {mode_tip}>
      <StackPanel Orientation="Horizontal" Spacing="6"><FontIcon x:Name="ModeIcon" Glyph="{rect}" FontSize="16" FontFamily="{FONT}"/><FontIcon Glyph="{chev}" FontSize="8" FontFamily="{FONT}"/></StackPanel>
      <Button.Flyout><MenuFlyout Placement="Bottom">{mode_items}</MenuFlyout></Button.Flyout>
    </Button>
    <Button x:Name="DelayButton" Width="48" Margin="8,0,0,0" {subtle} {delay_tip}>
      <StackPanel Orientation="Horizontal" Spacing="6"><FontIcon Glyph="{clock}" FontSize="16" FontFamily="{FONT}"/><FontIcon Glyph="{chev}" FontSize="8" FontFamily="{FONT}"/></StackPanel>
      <Button.Flyout><MenuFlyout Placement="Bottom">{delay_items}</MenuFlyout></Button.Flyout>
    </Button>
    <Border Width="1" Height="32" Margin="8,0,8,0" Background="{{ThemeResource DividerStrokeColorDefaultBrush}}"/>
    <Button x:Name="TextExtractor" Width="40" {subtle} {text_tip}>{textx}</Button>
  </StackPanel>
  <Button x:Name="More" Grid.Column="1" Width="40" Margin="0,0,8,0" {subtle} {more_tip}>
    {more}
    <Button.Flyout><MenuFlyout Placement="BottomEdgeAlignedRight">
      <MenuFlyoutItem x:Name="OpenFile" Text="{open}"><MenuFlyoutItem.Icon>{openi}</MenuFlyoutItem.Icon><MenuFlyoutItem.KeyboardAccelerators><KeyboardAccelerator Modifiers="Control" Key="O"/></MenuFlyoutItem.KeyboardAccelerators></MenuFlyoutItem>
      <MenuFlyoutItem x:Name="OpenSettings" Text="{settings}"><MenuFlyoutItem.Icon>{gear}</MenuFlyoutItem.Icon></MenuFlyoutItem>
    </MenuFlyout></Button.Flyout>
  </Button>
</Grid>
<Grid x:Name="Landing" Grid.Row="1">
  <TextBlock x:Name="Hint" HorizontalAlignment="Center" VerticalAlignment="Center" FontSize="14"/>
</Grid>
<Grid x:Name="SettingsHost" Grid.Row="0" Grid.RowSpan="2" Visibility="Collapsed"/>
</Grid>"#,
        new_tip = tip(tr(S::NewTip)),
        plus = glyph(0xE710),
        new = esc(tr(S::New)),
        snip_tip = tip(tr(S::SnipMode)),
        rec_tip = tip(tr(S::RecordMode)),
        cam = icon(0xE722, 16),
        vid = icon(0xE714, 16),
        mode_tip = tip(tr(S::SnippingMode)),
        rect = glyph(MODES[0].1),
        chev = glyph(0xE70D),
        delay_tip = tip(tr(S::Delay)),
        clock = glyph(0xE916),
        text_tip = tip(tr(S::TextExtractor)),
        textx = icon(0xF4A5, 16),
        more_tip = tip(tr(S::MoreOptions)),
        more = icon(0xE712, 16),
        open = esc(tr(S::OpenFile)),
        openi = icon(0xE8E5, 16),
        settings = esc(tr(S::Settings)),
        gear = icon(0xE713, 16),
    )
}

/// The landing hint: "Press ⊞ + Shift + S to start a snip", keys in bold.
fn set_hint(root: &x::FrameworkElement) {
    let Some(t) = find::<x::TextBlock>(root, "Hint") else { return };
    let rec = RECORD.with(|r| r.get());
    let key = if rec { "R" } else { "S" };
    let (press, rest) = (tr(S::Press), tr(if rec { S::PressToRecord } else { S::PressToSnip }));
    // Built as text so the bold runs come out of XAML, not code.
    let xaml = format!(
        r#"<TextBlock {NS} HorizontalAlignment="Center" VerticalAlignment="Center" FontSize="14">{p}<Run FontFamily="{FONT}" Text="{win}"/><Run FontWeight="SemiBold" Text=" + Shift + {key}"/> {rest}</TextBlock>"#,
        p = if press.is_empty() { String::new() } else { format!("{} ", esc(press)) },
        win = glyph(0xE782),
        rest = esc(rest)
    );
    if let (Ok(new), Some(parent)) = (load(&xaml), find::<x::Panel>(root, "Landing")) {
        if let Ok(children) = parent.Children() {
            let _ = children.Clear();
            if let Ok(e) = new.cast::<x::UIElement>() {
                let _ = children.Append(&e);
            }
        }
        let _ = t;
    }
}

fn set_kind(record: bool) {
    RECORD.with(|r| r.set(record));
    with_root(|root| {
        if let Some(t) = find::<x::ToggleButton>(root, "KindSnip") {
            let _ = t.SetIsChecked(Some(!record));
        }
        if let Some(t) = find::<x::ToggleButton>(root, "KindRecord") {
            let _ = t.SetIsChecked(Some(record));
        }
        // Mode and delay apply to snips only.
        if let Some(c) = find::<x::Control>(root, "ModeButton") {
            let _ = c.SetIsEnabled(!record);
        }
        if let Some(c) = find::<x::Control>(root, "DelayButton") {
            let _ = c.SetIsEnabled(!record);
        }
        set_hint(root);
    });
}

fn with_root(f: impl FnOnce(&x::FrameworkElement)) {
    ROOT.with(|r| {
        if let Some(root) = r.borrow().as_ref() {
            f(root)
        }
    });
}

fn new_capture() {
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
    let m = MODES.iter().position(|(n, _)| Some(*n) == s.last_mode.as_deref()).unwrap_or(0);
    MODE.with(|c| c.set(m));
    if let Some(i) = find::<x::FontIcon>(&root, "ModeIcon") {
        let _ = i.SetGlyph(&char::from_u32(MODES[m].1).unwrap().to_string());
    }
    on_click(&root, "NewCapture", new_capture);
    on_click(&root, "KindSnip", || set_kind(false));
    on_click(&root, "KindRecord", || set_kind(true));
    for i in 0..MODES.len() {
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
        on_click(&root, &format!("Delay{i}"), move || DELAY.with(|c| c.set(i)));
    }
    on_click(&root, "TextExtractor", || crate::app::post(vec!["--text".into()]));
    on_click(&root, "OpenSettings", show_settings);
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
    let Ok(el) = root.cast::<x::UIElement>() else { return false };
    match super::create_window(tr(S::AppName), &el, (1100, 720), (500, 360)) {
        Ok(h) => {
            MAIN.store(h.0 as isize, Ordering::SeqCst);
            ROOT.with(|r| *r.borrow_mut() = Some(root));
            super::on_close(h, || {
                MAIN.store(0, Ordering::SeqCst);
                ROOT.with(|r| *r.borrow_mut() = None);
                SETTINGS.with(|r| *r.borrow_mut() = None);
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
    with_root(|root| {
        set_visible(root, "SettingsHost", false);
        set_visible(root, "TopBar", true);
        set_visible(root, "Landing", true);
    });
}

fn show_settings() {
    let have = SETTINGS.with(|s| s.borrow().is_some());
    if !have {
        match super::settings::build(|| show_home()) {
            Ok(page) => {
                with_root(|root| {
                    if let (Some(host), Ok(el)) = (find::<x::Panel>(root, "SettingsHost"), page.cast::<x::UIElement>()) {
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
    with_root(|root| {
        set_visible(root, "TopBar", false);
        set_visible(root, "Landing", false);
        set_visible(root, "SettingsHost", true);
    });
}

/// Re-reads settings into the open settings page, if any.
pub fn refresh_settings() {
    SETTINGS.with(|s| {
        if let Some(p) = s.borrow().as_ref() {
            super::settings::refresh(p);
        }
    });
}
