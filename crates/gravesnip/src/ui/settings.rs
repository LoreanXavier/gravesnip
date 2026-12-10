//! The settings page. Layout and sizes follow the original's settings page
//! measured at 100% scale (see docs/parity.md); the markup is our own.

use super::markup::{
    esc, find, glyph, load, on_checked, on_click, on_selection, on_toggled, on_value, set_enabled,
    set_on, set_text, set_visible, NS,
};
use crate::strings::{tr, S};
use gravesnip_core::recording::{Codec, Quality, Resolution};
use gravesnip_core::settings::{Settings, Theme};
use gravesnip_xaml as x;

// Sizes measured on the original (effective pixels).
const PAGE_MARGIN: i32 = 56;
const CARD_HEIGHT: i32 = 64;
const CARD_GAP: i32 = 4;
const CARD_PAD_RIGHT: i32 = 56;
const SUB_INDENT: i32 = 32;

fn header(text: &str, first: bool) -> String {
    let (top, bottom) = if first { (15, 5) } else { (24, 9) };
    format!(
        r#"<TextBlock Text="{}" FontSize="14" Margin="0,{top},0,{bottom}"/>"#,
        esc(text)
    )
}

fn texts(title: &str, sub: Option<&str>) -> String {
    let sub = sub
        .map(|s| format!(r#"<TextBlock Text="{}" FontSize="12" Margin="0,1,0,-1" Opacity="0.78" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}" TextWrapping="Wrap"/>"#, esc(s)))
        .unwrap_or_default();
    // Lifted to the original's text positions: 1 px for one line, 2 px
    // (title) and 1 px (description) for two (a negative top margin of 2n
    // moves a centred block up by n).
    let lift = if sub.is_empty() { 2 } else { 4 };
    format!(
        r#"<StackPanel VerticalAlignment="Center" Margin="0,-{lift},16,0"><TextBlock Text="{}" FontSize="14" TextWrapping="Wrap"/>{sub}</StackPanel>"#,
        esc(title)
    )
}

fn toggle(name: &str, on: bool) -> String {
    format!(
        r#"<ToggleSwitch x:Name="{name}" IsOn="{on}" OnContent="{}" OffContent="{}" MinWidth="0" HorizontalAlignment="Right" VerticalAlignment="Center" Grid.Column="2"/>"#,
        esc(tr(S::On)),
        esc(tr(S::Off)),
    )
}

fn icon_texts(cp: u32, title: &str) -> String {
    format!(
        r#"<StackPanel Orientation="Horizontal" VerticalAlignment="Center" Margin="0,-2,0,0"><FontIcon Glyph="{}" FontSize="16" FontFamily="Segoe Fluent Icons,Segoe MDL2 Assets" Margin="0,0,16,0"/><TextBlock Text="{}" FontSize="14" VerticalAlignment="Center" TextWrapping="Wrap"/></StackPanel>"#,
        glyph(cp),
        esc(title)
    )
}

/// A plain settings card: text on the left, a control on the right.
fn card(left: &str, right: &str) -> String {
    format!(
        r#"<Grid MinHeight="{CARD_HEIGHT}" Margin="0,{CARD_GAP},0,0" Padding="16,0,{CARD_PAD_RIGHT},0" CornerRadius="{{ThemeResource ControlCornerRadius}}" BorderThickness="1" Background="{{ThemeResource CardBackgroundFillColorDefaultBrush}}" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}">
  <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
  {left}
  {right}
</Grid>"#
    )
}

/// A card that expands to show more rows.
fn expander(name: &str, left: &str, right: &str, content: &str, expanded: bool) -> String {
    format!(
        r#"<muxc:Expander x:Name="{name}" IsExpanded="{expanded}" Margin="0,{CARD_GAP},0,0" Padding="0" HorizontalAlignment="Stretch" HorizontalContentAlignment="Stretch" MinHeight="0">
  <muxc:Expander.Header>
    <Grid MinHeight="{CARD_HEIGHT}" Margin="0,0,{pr},0">
      <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
      {left}
      {right}
    </Grid>
  </muxc:Expander.Header>
  <StackPanel Margin="{ind},0,0,0">{content}</StackPanel>
</muxc:Expander>"#,
        pr = CARD_PAD_RIGHT - 60,
        ind = SUB_INDENT,
    )
}

fn sub_row(left: &str, right: &str) -> String {
    format!(
        r#"<Grid MinHeight="62" Margin="0,0,{pr},0"><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>{left}{right}</Grid>"#,
        pr = CARD_PAD_RIGHT + 16,
    )
}

fn folder_row(title: &str, path_name: &str, change: &str, open: &str) -> String {
    sub_row(
        &format!(
            r#"<StackPanel VerticalAlignment="Center" Margin="0,-2,0,0"><TextBlock Text="{}" FontSize="14"/><StackPanel Orientation="Horizontal"><TextBlock x:Name="{path_name}" FontSize="12" Opacity="0.78" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}" VerticalAlignment="Center"/><HyperlinkButton x:Name="{change}" Padding="2,0,4,0" FontSize="12" VerticalAlignment="Center"><TextBlock Text="{}" TextDecorations="Underline"/></HyperlinkButton></StackPanel></StackPanel>"#,
            esc(title),
            esc(tr(S::Change))
        ),
        &format!(
            r#"<Button x:Name="{open}" Content="{}" Grid.Column="2" VerticalAlignment="Center" Margin="0,2,0,0"/>"#,
            esc(tr(S::OpenFolder))
        ),
    )
}

fn combo(name: &str, items: &[String], selected: usize) -> String {
    let items: String = items
        .iter()
        .map(|i| format!(r#"<ComboBoxItem Content="{}"/>"#, esc(i)))
        .collect();
    format!(
        r#"<ComboBox x:Name="{name}" SelectedIndex="{selected}" MinWidth="200" Grid.Column="2" VerticalAlignment="Center">{items}</ComboBox>"#
    )
}

const RESOLUTIONS: [Resolution; 4] = [
    Resolution::Native,
    Resolution::P1440,
    Resolution::P1080,
    Resolution::P720,
];
const FPS: [u32; 4] = [60, 30, 24, 120];
const CODECS: [Codec; 3] = [Codec::H264, Codec::Hevc, Codec::Av1];
const QUALITIES: [Quality; 4] = [
    Quality::Standard,
    Quality::High,
    Quality::Maximum,
    Quality::Custom,
];
const AUDIO: [u32; 4] = [128, 192, 256, 320];

pub fn page_xaml(s: &Settings) -> String {
    let r = &s.recording;
    let idx = |found: Option<usize>| found.unwrap_or(0);
    let mut o = String::new();
    o += &format!(
        r#"<Grid {NS} x:Name="SettingsRoot" Background="Transparent"><ScrollViewer x:Name="SettingsScroll" VerticalScrollBarVisibility="Auto"><StackPanel>"#
    );
    // Header: back button and title; it scrolls with the page, as in the
    // original.
    o += &format!(
        r#"<StackPanel Orientation="Horizontal" Margin="0,14,0,0" Height="48"><Button x:Name="Back" Width="48" Height="48" Margin="0,4,0,0" Background="Transparent" BorderThickness="0" ToolTipService.ToolTip="{}" AutomationProperties.Name="{}"><FontIcon Glyph="{}" FontSize="16" FontFamily="Segoe Fluent Icons,Segoe MDL2 Assets"/></Button><TextBlock Text="{}" FontSize="20" FontWeight="SemiBold" VerticalAlignment="Center" Margin="7,0,0,0"/></StackPanel>"#,
        esc(tr(S::Back)),
        esc(tr(S::Back)),
        glyph(0xE72B),
        esc(tr(S::Settings))
    );
    o += &format!(r#"<StackPanel Margin="{PAGE_MARGIN},0,{PAGE_MARGIN},32" MaxWidth="1600">"#);

    // Snipping
    o += &header(tr(S::SecSnipping), true);
    o += &card(
        &texts(tr(S::AutoCopy), Some(tr(S::AutoCopyShotSub))),
        &toggle("AutoCopy", s.auto_copy_changes),
    );
    o += &expander(
        "AutoSaveShotsExp",
        &texts(tr(S::AutoSaveShots), None),
        &toggle("AutoSaveShots", s.auto_save_screenshots),
        &folder_row(tr(S::ShotsSavedTo), "ShotsPath", "ShotsChange", "ShotsOpen"),
        s.auto_save_screenshots,
    );
    o += &card(
        &texts(tr(S::AskSaveShots), None),
        &toggle("AskSaveShots", s.ask_to_save_edited),
    );
    o += &card(
        &texts(tr(S::MultiWindows), Some(tr(S::MultiWindowsSub))),
        &toggle("MultiWindows", s.multiple_windows),
    );
    let border_rows = sub_row(
        &texts(tr(S::BorderColor), None),
        r#"<Button x:Name="BorderColor" Width="40" Height="40" Padding="6" Grid.Column="2"><Border x:Name="BorderSwatch" CornerRadius="2" HorizontalAlignment="Stretch" VerticalAlignment="Stretch"/></Button>"#,
    ) + &sub_row(
        &texts(tr(S::BorderThickness), None),
        &format!(
            r#"<StackPanel Orientation="Horizontal" Grid.Column="2"><Slider x:Name="BorderThickness" Minimum="1" Maximum="24" StepFrequency="1" Value="{}" Width="140" VerticalAlignment="Center"/><TextBlock x:Name="BorderThicknessText" Width="32" Margin="12,0,0,0" VerticalAlignment="Center"/></StackPanel>"#,
            s.outline_thickness_clamped()
        ),
    );
    o += &expander(
        "BorderExp",
        &texts(tr(S::AddBorder), None),
        &toggle("AddBorder", s.snip_outline),
        &border_rows,
        false,
    );
    o += &card(
        &texts(tr(S::Hdr), Some(tr(S::HdrSub))),
        &toggle("Hdr", s.hdr_color_corrector),
    );

    // Screen recording
    o += &header(tr(S::SecRecording), false);
    o += &card(
        &texts(tr(S::AutoCopy), Some(tr(S::AutoCopyRecSub))),
        &toggle("AutoCopyRec", s.auto_copy_changes),
    );
    o += &expander(
        "AutoSaveRecsExp",
        &texts(tr(S::AutoSaveRecs), None),
        &toggle("AutoSaveRecs", s.auto_save_recordings),
        &folder_row(tr(S::RecsSavedTo), "RecsPath", "RecsChange", "RecsOpen"),
        s.auto_save_recordings,
    );
    o += &card(
        &texts(tr(S::AskSaveRecs), None),
        &toggle("AskSaveRecs", s.ask_to_save_edited),
    );
    o += &card(
        &icon_texts(0xE720, tr(S::MicDefault)),
        &toggle("MicDefault", s.mic_on_by_default),
    );
    o += &card(
        &icon_texts(0xE7F3, tr(S::SysAudioDefault)),
        &toggle("SysAudioDefault", s.system_audio_on_by_default),
    );
    let res_items: Vec<String> = RESOLUTIONS
        .iter()
        .map(|r| match r {
            Resolution::Native => tr(S::ResNative).to_string(),
            Resolution::P1440 => "1440p".into(),
            Resolution::P1080 => "1080p".into(),
            Resolution::P720 => "720p".into(),
        })
        .collect();
    let fps_items: Vec<String> = FPS.iter().map(|f| format!("{f} {}", tr(S::Fps))).collect();
    let codec_items: Vec<String> = vec![
        "H.264 (MP4)".into(),
        "HEVC (MP4)".into(),
        "AV1 (MP4)".into(),
    ];
    let q_items: Vec<String> = vec![
        tr(S::QStandard).into(),
        tr(S::QHigh).into(),
        tr(S::QMaximum).into(),
        tr(S::QCustom).into(),
    ];
    let a_items: Vec<String> = AUDIO.iter().map(|a| format!("{a} kbps")).collect();
    let quality_rows = sub_row(
        &texts(tr(S::Resolution), None),
        &combo(
            "RecResolution",
            &res_items,
            idx(RESOLUTIONS.iter().position(|x| *x == r.resolution)),
        ),
    ) + &sub_row(
        &texts(tr(S::FrameRate), None),
        &combo(
            "RecFps",
            &fps_items,
            idx(FPS.iter().position(|x| *x == r.fps)),
        ),
    ) + &sub_row(
        &texts(tr(S::VideoFormat), None),
        &combo(
            "RecCodec",
            &codec_items,
            idx(CODECS.iter().position(|x| *x == r.codec)),
        ),
    ) + &sub_row(
        &texts(tr(S::Quality), None),
        &combo(
            "RecQuality",
            &q_items,
            idx(QUALITIES.iter().position(|x| *x == r.quality)),
        ),
    ) + &sub_row(
        &texts(tr(S::Bitrate), None),
        &format!(
            r#"<muxc:NumberBox x:Name="RecBitrate" Value="{}" Minimum="500" Maximum="200000" SmallChange="1000" LargeChange="5000" SpinButtonPlacementMode="Compact" MinWidth="200" Grid.Column="2" VerticalAlignment="Center"/>"#,
            r.bitrate_kbps
        ),
    ) + &sub_row(
        &texts(tr(S::AudioQuality), None),
        &combo(
            "RecAudio",
            &a_items,
            idx(AUDIO.iter().position(|x| *x == r.audio_bitrate_kbps)),
        ),
    ) + &sub_row(
        &texts(tr(S::ShowCursor), None),
        &toggle("RecCursor", r.show_cursor),
    );
    o += &expander(
        "RecQualityExp",
        &texts(tr(S::RecQuality), Some(tr(S::RecQualitySub))),
        "",
        &quality_rows,
        false,
    );

    // Shortcuts
    o += &header(tr(S::SecShortcuts), false);
    o += &card(
        &texts(tr(S::PrintScreen), None),
        &format!(
            r#"<HyperlinkButton x:Name="PrintScreenLink" Content="{}" Grid.Column="2" VerticalAlignment="Center"/>"#,
            esc(tr(S::ChangeInWindows))
        ),
    );
    o += &card(
        &format!(
            r#"<StackPanel VerticalAlignment="Center" Margin="0,0,16,0"><TextBlock Text="{}" FontSize="14"/><TextBlock x:Name="HandlerState" FontSize="12" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}"/></StackPanel>"#,
            esc(tr(S::DefaultHandler))
        ),
        &format!(
            r#"<Button x:Name="SetDefault" Content="{}" Grid.Column="2" VerticalAlignment="Center"/>"#,
            esc(tr(S::SetDefault))
        ),
    );

    // Startup and updates (ours)
    o += &header(tr(S::SecStartup), false);
    o += &card(
        &texts(tr(S::StartAtLogin), Some(tr(S::StartAtLoginSub))),
        &toggle("StartAtLogin", s.start_at_login),
    );
    o += &card(
        &texts(tr(S::CheckUpdates), Some(tr(S::CheckUpdatesSub))),
        &toggle("CheckUpdates", s.check_for_updates),
    );

    // Appearance
    o += &header(tr(S::SecAppearance), false);
    let radios = format!(
        r#"<StackPanel Margin="0,8,0,8"><RadioButton x:Name="ThemeLight" GroupName="Theme" Content="{}" IsChecked="{}"/><RadioButton x:Name="ThemeDark" GroupName="Theme" Content="{}" IsChecked="{}"/><RadioButton x:Name="ThemeSystem" GroupName="Theme" Content="{}" IsChecked="{}"/></StackPanel>"#,
        esc(tr(S::Light)),
        s.theme == Theme::Light,
        esc(tr(S::Dark)),
        s.theme == Theme::Dark,
        esc(tr(S::UseSystem)),
        s.theme == Theme::System
    );
    o += &expander(
        "ThemeExp",
        &texts(tr(S::AppTheme), None),
        "",
        &radios,
        false,
    );

    // About
    o += &format!(
        r#"<StackPanel Margin="{SUB_INDENT},24,0,0" Spacing="0">
<TextBlock Text="{}" FontSize="14" FontWeight="SemiBold" Margin="0,0,0,13"/>
<TextBlock Text="gravesnip {}" FontSize="14" Margin="0,0,0,13"/>
<TextBlock Text="{}" FontSize="14" Margin="0,0,0,12"/>
<HyperlinkButton x:Name="SourceLink" Content="{}" Margin="0,0,0,13"/>
<HyperlinkButton x:Name="LicenseLink" Content="{}" Margin="0,0,0,24"/>
<Button x:Name="Feedback" Content="{}" Padding="25,5,25,6"/>
</StackPanel>"#,
        esc(tr(S::AboutApp)),
        env!("CARGO_PKG_VERSION"),
        esc(&format!("MIT · {}", tr(S::Unaffiliated))),
        esc(tr(S::SourceCode)),
        esc(tr(S::License)),
        esc(tr(S::SendFeedback)),
    );
    o += "</StackPanel></StackPanel></ScrollViewer></Grid>";
    o
}

pub const REPO: &str = "https://github.com/LoreanXavier/gravesnip";

/// The last "Set as default" did not make gravesnip the default.
static PICK_NOT_SET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Windows' dialog is open.
static PICKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// "Set as default": Windows' one-click dialog, then the result on the
/// page (see `defaults`).
fn pick_default() {
    use std::sync::atomic::Ordering;
    if PICKING.swap(true, Ordering::SeqCst) {
        return;
    }
    super::home::refresh_settings();
    let parent = super::home::main_hwnd().0 as isize;
    std::thread::spawn(move || {
        let o = crate::defaults::open_picker(windows::Win32::Foundation::HWND(parent as _));
        let set = o == crate::defaults::Outcome::Set;
        PICK_NOT_SET.store(!set, Ordering::SeqCst);
        PICKING.store(false, Ordering::SeqCst);
        if set {
            crate::app::handler_became_default();
        }
        super::run(super::home::refresh_settings);
        if set || o == crate::defaults::Outcome::Suppressed {
            return;
        }
        // Windows' dialog or the Settings page may still be open: keep
        // looking for two minutes, like the Win+Shift+S window does.
        for _ in 0..120 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if PICKING.load(Ordering::SeqCst) {
                return; // a new attempt has its own result
            }
            if crate::registration::is_default_handler() {
                PICK_NOT_SET.store(false, Ordering::SeqCst);
                crate::app::handler_became_default();
                super::run(super::home::refresh_settings);
                return;
            }
        }
    });
}

fn folder_text(p: &std::path::Path) -> String {
    p.display().to_string()
}

/// Fills in the parts that change while the page is open.
pub fn refresh(root: &x::FrameworkElement) {
    let s = crate::app::settings();
    set_text(
        root,
        "ShotsPath",
        &folder_text(&crate::app::screenshots_dir(&s)),
    );
    set_text(
        root,
        "RecsPath",
        &folder_text(&crate::app::recordings_dir(&s)),
    );
    set_text(
        root,
        "BorderThicknessText",
        &format!("{} px", s.outline_thickness_clamped()),
    );
    if let Some(b) = find::<x::Border>(root, "BorderSwatch") {
        let (r, g, bl) = s.outline_color.rgb().unwrap_or((232, 17, 35));
        if let Ok(brush) = x::SolidColorBrush::CreateInstanceWithColor(x::Color {
            a: 255,
            r,
            g,
            b: bl,
        }) {
            let _ = b.SetBackground(&brush);
        }
    }
    let default = crate::registration::is_default_handler();
    let tried = PICK_NOT_SET.load(std::sync::atomic::Ordering::SeqCst);
    set_text(
        root,
        "HandlerState",
        tr(match (default, tried) {
            (true, _) => S::DefaultHandlerYes,
            (false, true) => S::DefaultHandlerNotYet,
            (false, false) => S::DefaultHandlerNo,
        }),
    );
    set_visible(root, "SetDefault", !default);
    set_enabled(
        root,
        "SetDefault",
        !PICKING.load(std::sync::atomic::Ordering::SeqCst),
    );
    set_enabled(root, "RecBitrate", s.recording.quality == Quality::Custom);
    set_on(root, "AutoCopyRec", s.auto_copy_changes);
    set_on(root, "AutoCopy", s.auto_copy_changes);
}

/// Test hook (parity captures): GRAVESNIP_TEST_SCROLL=<px> scrolls the page
/// to that offset once it is laid out.
fn test_scroll(root: &x::FrameworkElement) {
    use windows_core::Interface;
    let Some(y) = std::env::var("GRAVESNIP_TEST_SCROLL")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
    else {
        return;
    };
    if let Some(sv) = find::<x::ScrollViewer>(root, "SettingsScroll") {
        let Ok(fe) = sv.cast::<x::FrameworkElement>() else {
            return;
        };
        let _ = fe
            .LayoutUpdated(move |_, _| {
                if let Some(sv) = TEST_SV.with(|t| t.borrow().clone()) {
                    let max = sv.ScrollableHeight().unwrap_or(0.0);
                    let to = y.min(max);
                    if max > 0.0 && (sv.VerticalOffset().unwrap_or(0.0) - to).abs() > 0.5 {
                        if let Ok(sv2) = sv.cast::<x::IScrollViewer2>() {
                            let _ = sv2.ChangeViewWithOptionalAnimation(None, Some(to), None, true);
                        }
                    }
                }
            })
            .map(|r| r.forget());
        TEST_SV.with(|t| *t.borrow_mut() = Some(sv));
    }
}

thread_local! {
    static TEST_SV: std::cell::RefCell<Option<x::ScrollViewer>> = const { std::cell::RefCell::new(None) };
}

/// Builds the page and wires every control to the settings store.
pub fn build(
    on_back: impl Fn() + Send + Sync + 'static,
) -> windows_core::Result<x::FrameworkElement> {
    use crate::app::update_settings as up;
    let root = load(&page_xaml(&crate::app::settings()))?;
    refresh(&root);
    on_click(&root, "Back", on_back);
    test_scroll(&root);

    on_toggled(&root, "AutoCopy", |v| up(|s| s.auto_copy_changes = v));
    on_toggled(&root, "AutoCopyRec", |v| up(|s| s.auto_copy_changes = v));
    on_toggled(&root, "AutoSaveShots", |v| {
        up(|s| s.auto_save_screenshots = v)
    });
    on_toggled(&root, "AskSaveShots", |v| up(|s| s.ask_to_save_edited = v));
    on_toggled(&root, "AskSaveRecs", |v| up(|s| s.ask_to_save_edited = v));
    on_toggled(&root, "MultiWindows", |v| up(|s| s.multiple_windows = v));
    on_toggled(&root, "AddBorder", |v| up(|s| s.snip_outline = v));
    on_toggled(&root, "Hdr", |v| up(|s| s.hdr_color_corrector = v));
    on_toggled(&root, "AutoSaveRecs", |v| {
        up(|s| s.auto_save_recordings = v)
    });
    on_toggled(&root, "MicDefault", |v| up(|s| s.mic_on_by_default = v));
    on_toggled(&root, "SysAudioDefault", |v| {
        up(|s| s.system_audio_on_by_default = v)
    });
    on_toggled(&root, "StartAtLogin", |v| up(|s| s.start_at_login = v));
    on_toggled(&root, "CheckUpdates", |v| up(|s| s.check_for_updates = v));
    on_toggled(&root, "RecCursor", |v| up(|s| s.recording.show_cursor = v));
    on_value(&root, "BorderThickness", |v| {
        up(|s| s.outline_thickness = v.round() as u32);
        super::home::refresh_settings();
    });

    on_selection(&root, "RecResolution", |i| {
        up(|s| s.recording.resolution = RESOLUTIONS[i.clamp(0, 3) as usize])
    });
    on_selection(&root, "RecFps", |i| {
        up(|s| s.recording.fps = FPS[i.clamp(0, 3) as usize])
    });
    on_selection(&root, "RecCodec", |i| {
        up(|s| s.recording.codec = CODECS[i.clamp(0, 2) as usize])
    });
    on_selection(&root, "RecQuality", |i| {
        up(|s| s.recording.quality = QUALITIES[i.clamp(0, 3) as usize]);
        super::home::refresh_settings();
    });
    on_selection(&root, "RecAudio", |i| {
        up(|s| s.recording.audio_bitrate_kbps = AUDIO[i.clamp(0, 3) as usize])
    });
    if let Some(nb) = find::<x::NumberBox>(&root, "RecBitrate") {
        if let Ok(r) = nb.ValueChanged(|_, a| {
            if let Some(a) = a.as_ref() {
                let v = a.NewValue().unwrap_or(f64::NAN);
                if v.is_finite() {
                    up(|s| s.recording.bitrate_kbps = v.round().clamp(500.0, 200_000.0) as u32);
                }
            }
        }) {
            r.forget();
        }
    }

    on_checked(&root, "ThemeLight", || up(|s| s.theme = Theme::Light));
    on_checked(&root, "ThemeDark", || up(|s| s.theme = Theme::Dark));
    on_checked(&root, "ThemeSystem", || up(|s| s.theme = Theme::System));

    on_click(&root, "ShotsOpen", || {
        crate::registration::shell_open(
            &crate::app::screenshots_dir(&crate::app::settings()).to_string_lossy(),
        )
    });
    on_click(&root, "RecsOpen", || {
        crate::registration::shell_open(
            &crate::app::recordings_dir(&crate::app::settings()).to_string_lossy(),
        )
    });
    on_click(&root, "ShotsChange", || {
        if let Some(p) = crate::dialogs::pick_folder(super::home::main_hwnd()) {
            up(|s| s.screenshot_folder = Some(p));
            super::home::refresh_settings();
        }
    });
    on_click(&root, "RecsChange", || {
        if let Some(p) = crate::dialogs::pick_folder(super::home::main_hwnd()) {
            up(|s| s.recording_folder = Some(p));
            super::home::refresh_settings();
        }
    });
    on_click(&root, "BorderColor", || {
        let cur = crate::app::settings()
            .outline_color
            .rgb()
            .unwrap_or((232, 17, 35));
        if let Some((r, g, b)) = crate::dialogs::pick_color(super::home::main_hwnd(), cur) {
            up(|s| {
                s.outline_color = gravesnip_core::settings::Color(format!("#{r:02X}{g:02X}{b:02X}"))
            });
            super::home::refresh_settings();
        }
    });
    on_click(&root, "PrintScreenLink", || {
        crate::registration::shell_open("ms-settings:easeofaccess-keyboard")
    });
    on_click(&root, "SetDefault", pick_default);
    on_click(&root, "SourceLink", || {
        crate::registration::shell_open(REPO)
    });
    on_click(&root, "LicenseLink", || {
        crate::registration::shell_open(&format!("{REPO}/blob/main/LICENSE"))
    });
    on_click(&root, "Feedback", || {
        crate::registration::shell_open(&format!("{REPO}/issues/new"))
    });
    Ok(root)
}
