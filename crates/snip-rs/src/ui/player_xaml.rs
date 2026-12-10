//! Markup for the recording player: the Trim button (middle of the top
//! bar), the command bar (right) and the video area with its transport and
//! trim bar. Written from the measurements in re/notes (TrimView bar max
//! width 720, visible bar 48 high, 24 px side margins); nothing here is
//! taken from the original's files.

use super::editor_xaml::{icon, tip, FONT};
use super::markup::{esc, glyph, NS};
use crate::strings::{tr, S};

const SUBTLE: &str = r#"Padding="0" Background="Transparent" BorderThickness="0""#;

/// Trim button, and the Apply / Cancel pair shown while trimming.
pub fn middle() -> String {
    format!(
        r#"<Grid {NS} x:Name="PlMiddle" VerticalAlignment="Center">
<Button x:Name="PlTrim" MinWidth="80" Height="36" Padding="12,0,12,0" Background="Transparent" BorderThickness="0" {tt}>
  <StackPanel Orientation="Horizontal" Spacing="8">{ti}<TextBlock Text="{t}" VerticalAlignment="Center"/></StackPanel>
</Button>
<StackPanel x:Name="PlTrimBar" Orientation="Horizontal" Spacing="4" Visibility="Collapsed">
  <Button x:Name="PlApply" MinWidth="84" Height="32" Style="{{ThemeResource AccentButtonStyle}}" {at}><StackPanel Orientation="Horizontal" Spacing="8">{ai}<TextBlock Text="{a}"/></StackPanel></Button>
  <Button x:Name="PlCancel" MinWidth="84" Height="32" {ct}><StackPanel Orientation="Horizontal" Spacing="8">{ci}<TextBlock Text="{c}"/></StackPanel></Button>
  <muxc:ProgressRing x:Name="PlBusy" Width="24" Height="24" Margin="8,0,0,0" IsActive="False" Visibility="Collapsed"/>
</StackPanel>
</Grid>"#,
        tt = tip(tr(S::PlTrimTip)),
        ti = icon(0xE78A, 16),
        t = esc(tr(S::PlTrim)),
        at = tip(tr(S::PlApplyTip)),
        ai = icon(0xE73E, 16),
        a = esc(tr(S::PlApply)),
        ct = tip(tr(S::PlCancelTip)),
        ci = icon(0xE711, 16),
        c = esc(tr(S::PlGifCancel)),
    )
}

fn menu_item(name: &str, text: &str, cp: u32) -> String {
    format!(
        r#"<MenuFlyoutItem x:Name="{name}" Text="{}"><MenuFlyoutItem.Icon>{}</MenuFlyoutItem.Icon></MenuFlyoutItem>"#,
        esc(text),
        icon(cp, 16)
    )
}

/// Save, Copy, Share, Create GIF, separator, More.
pub fn right() -> String {
    let b = |name: &str, t: &str, cp: u32| {
        format!(
            r#"<Button x:Name="{name}" Width="36" Height="36" Margin="2,0,2,0" {SUBTLE} {}>{}</Button>"#,
            tip(t),
            icon(cp, 16)
        )
    };
    format!(
        r#"<StackPanel {NS} x:Name="PlCmdBar" Orientation="Horizontal" VerticalAlignment="Center">
{save}{copy}{share}{gif}
<Rectangle Width="1" Height="24" Margin="7,0,7,0" VerticalAlignment="Center" Fill="{{ThemeResource DividerStrokeColorDefaultBrush}}"/>
<Button x:Name="PlMore" Width="36" Height="36" Margin="2,0,8,0" {SUBTLE} {more_tip}>{more_i}
  <Button.Flyout><MenuFlyout Placement="BottomEdgeAlignedRight">{folder}{settings}</MenuFlyout></Button.Flyout>
</Button>
</StackPanel>"#,
        save = b("PlSave", tr(S::PlSaveTip), 0xE74E),
        copy = b("PlCopy", tr(S::PlCopyTip), 0xE8C8),
        share = b("PlShare", tr(S::EdShare), 0xE72D),
        gif = b("PlGif", tr(S::PlCreateGifTip), 0xF4A9),
        more_tip = tip(tr(S::MoreOptions)),
        more_i = icon(0xE712, 16),
        folder = menu_item("PlFolder", tr(S::PlOpenFolder), 0xED25),
        settings = menu_item("PlSettings", tr(S::Settings), 0xE713),
    )
}

/// The video, the transport/trim bar under it, and a notice line.
pub fn body() -> String {
    let vol_fly = format!(
        r#"<Flyout x:Name="PlVolumeFlyout" Placement="Top"><StackPanel Orientation="Horizontal" Spacing="8">
<Button x:Name="PlMute" Width="36" Height="36" {SUBTLE} {mt}><FontIcon x:Name="PlMuteIcon" Glyph="{mg}" FontSize="16" FontFamily="{FONT}"/></Button>
<Slider x:Name="PlVolumeSlider" Width="140" Minimum="0" Maximum="100" StepFrequency="1" Value="100" VerticalAlignment="Center" AutomationProperties.Name="{vs}"/>
</StackPanel></Flyout>"#,
        mt = tip(tr(S::PlMuteTip)),
        mg = glyph(0xE767),
        vs = esc(tr(S::PlVolumeSlider)),
    );
    format!(
        r#"<Grid {NS} x:Name="PlBody">
<Grid.RowDefinitions><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
<Border Grid.RowSpan="2" Background="{{ThemeResource LayerFillColorDefaultBrush}}" BorderThickness="0,1,0,0" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}"/>
<MediaPlayerElement x:Name="PlVideo" Margin="24,24,24,12" Stretch="Uniform" AreTransportControlsEnabled="False" AutoPlay="False"/>
<Border x:Name="PlBar" Grid.Row="1" MaxWidth="720" MinHeight="64" Margin="24,0,24,24" Padding="8,0,8,0" CornerRadius="8" BorderThickness="1" Background="{{ThemeResource CardBackgroundFillColorDefaultBrush}}" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}">
  <Grid VerticalAlignment="Center" ColumnSpacing="8">
    <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
    <Button x:Name="PlPlay" Width="40" Height="40" {SUBTLE} {pt}><FontIcon x:Name="PlPlayIcon" Glyph="{pg}" FontSize="16" FontFamily="{FONT}"/></Button>
    <TextBlock x:Name="PlPos" Grid.Column="1" Text="0:00" VerticalAlignment="Center" FontSize="12" MinWidth="36"/>
    <Grid x:Name="PlTrack" Grid.Column="2" Height="48" Background="Transparent" AutomationProperties.Name="{track}">
      <Canvas x:Name="PlTrackCanvas" IsHitTestVisible="False">
        <Rectangle x:Name="PlRail" Height="4" RadiusX="2" RadiusY="2" Fill="&#x23;FF8C8C8C"/>
        <Rectangle x:Name="PlKept" Height="4" Fill="{{ThemeResource AccentFillColorDefaultBrush}}" Visibility="Collapsed"/>
        <Rectangle x:Name="PlDone" Height="4" RadiusX="2" RadiusY="2" Fill="{{ThemeResource AccentFillColorDefaultBrush}}"/>
        <Border x:Name="PlStartHandle" Width="12" Height="32" CornerRadius="4" Background="{{ThemeResource AccentFillColorDefaultBrush}}" Visibility="Collapsed" AutomationProperties.Name="{sh}"><Rectangle Width="2" Height="12" Fill="{{ThemeResource TextOnAccentFillColorPrimaryBrush}}"/></Border>
        <Border x:Name="PlEndHandle" Width="12" Height="32" CornerRadius="4" Background="{{ThemeResource AccentFillColorDefaultBrush}}" Visibility="Collapsed" AutomationProperties.Name="{eh}"><Rectangle Width="2" Height="12" Fill="{{ThemeResource TextOnAccentFillColorPrimaryBrush}}"/></Border>
        <Border x:Name="PlHead" Width="14" Height="20" CornerRadius="4" BorderThickness="1" Background="{{ThemeResource ControlSolidFillColorDefaultBrush}}" BorderBrush="{{ThemeResource ControlStrokeColorDefaultBrush}}"/>
      </Canvas>
    </Grid>
    <TextBlock x:Name="PlLen" Grid.Column="3" Text="0:00" VerticalAlignment="Center" FontSize="12" MinWidth="36" TextAlignment="Right"/>
    <Button x:Name="PlVolume" Grid.Column="4" Width="40" Height="40" {SUBTLE} {vt}><FontIcon x:Name="PlVolumeIcon" Glyph="{vg}" FontSize="16" FontFamily="{FONT}"/><Button.Flyout>{vol_fly}</Button.Flyout></Button>
  </Grid>
</Border>
<Border x:Name="PlToast" Visibility="Collapsed" HorizontalAlignment="Center" VerticalAlignment="Bottom" Margin="0,0,0,24" Padding="16,10,16,10" CornerRadius="8" BorderThickness="1" Background="{{ThemeResource AcrylicInAppFillColorDefaultBrush}}" BorderBrush="{{ThemeResource SurfaceStrokeColorFlyoutBrush}}"><StackPanel Orientation="Horizontal" Spacing="12"><muxc:ProgressRing x:Name="PlToastRing" Width="16" Height="16" IsActive="False" Visibility="Collapsed"/><TextBlock x:Name="PlToastText" TextWrapping="Wrap" MaxWidth="480"/></StackPanel></Border>
</Grid>"#,
        pt = tip(tr(S::PlPlay)),
        pg = glyph(0xF5B0),
        track = esc(tr(S::PlPlayVideo)),
        sh = esc(tr(S::PlStartHandle)),
        eh = esc(tr(S::PlEndHandle)),
        vt = tip(tr(S::PlVolume)),
        vg = glyph(0xE767),
    )
}

/// The Create GIF dialog (quality choice and size info).
pub fn gif_dialog(dark: bool) -> String {
    let radio = |name: &str, title: S, msg: S, fps: S, checked: bool| {
        format!(
            r#"<RadioButton x:Name="{name}" GroupName="PlGifQ" IsChecked="{checked}" Margin="0,4,0,4"><StackPanel><TextBlock Text="{}"/><TextBlock Text="{}" FontSize="12" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}" TextWrapping="Wrap"/><TextBlock Text="{}" FontSize="12" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}"/></StackPanel></RadioButton>"#,
            esc(tr(title)),
            esc(tr(msg)),
            esc(tr(fps)),
        )
    };
    format!(
        r#"<ContentDialog {NS} Title="{title}" PrimaryButtonText="{export}" SecondaryButtonText="{copy}" CloseButtonText="{cancel}" DefaultButton="Primary" RequestedTheme="{theme}">
<StackPanel Spacing="8" MinWidth="320">
  <TextBlock Text="{quality}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/>
  {high}{low}
  <TextBlock Text="{info}" Style="{{ThemeResource BodyStrongTextBlockStyle}}" Margin="0,8,0,0"/>
  <TextBlock x:Name="PlGifSize" TextWrapping="Wrap" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}"/>
</StackPanel>
</ContentDialog>"#,
        title = esc(tr(S::PlCreateGif)),
        export = esc(tr(S::PlGifExport)),
        copy = esc(tr(S::PlGifCopy)),
        cancel = esc(tr(S::PlGifCancel)),
        theme = if dark { "Dark" } else { "Light" },
        quality = esc(tr(S::PlGifQuality)),
        high = radio(
            "PlGifHigh",
            S::PlGifHigh,
            S::PlGifHighMsg,
            S::PlGifHighFps,
            true
        ),
        low = radio(
            "PlGifLow",
            S::PlGifLow,
            S::PlGifLowMsg,
            S::PlGifLowFps,
            false
        ),
        info = esc(tr(S::PlGifInfo)),
    )
}

/// A two-button notice dialog (GIF too long, GIF error).
pub fn notice(title: &str, body: &str, primary: Option<&str>, close: &str, dark: bool) -> String {
    let p = primary
        .map(|p| format!(r#" PrimaryButtonText="{}" DefaultButton="Primary""#, esc(p)))
        .unwrap_or_default();
    format!(
        r#"<ContentDialog {NS} Title="{}"{p} CloseButtonText="{}" RequestedTheme="{}"><TextBlock Text="{}" TextWrapping="Wrap"/></ContentDialog>"#,
        esc(title),
        esc(close),
        if dark { "Dark" } else { "Light" },
        esc(body),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balanced(s: &str) {
        let opens = s.matches('<').count();
        let closes = s.matches('>').count();
        assert_eq!(opens, closes, "unbalanced markup");
    }

    #[test]
    fn markup_is_balanced_and_named() {
        let all = format!("{}{}{}{}", middle(), right(), body(), gif_dialog(true));
        balanced(&all);
        for n in [
            "PlTrim",
            "PlTrimBar",
            "PlApply",
            "PlCancel",
            "PlBusy",
            "PlSave",
            "PlCopy",
            "PlShare",
            "PlGif",
            "PlMore",
            "PlFolder",
            "PlSettings",
            "PlVideo",
            "PlBar",
            "PlPlay",
            "PlPlayIcon",
            "PlPos",
            "PlTrack",
            "PlRail",
            "PlKept",
            "PlDone",
            "PlStartHandle",
            "PlEndHandle",
            "PlHead",
            "PlLen",
            "PlVolume",
            "PlVolumeIcon",
            "PlMute",
            "PlMuteIcon",
            "PlVolumeSlider",
            "PlToast",
            "PlToastRing",
            "PlToastText",
            "PlGifHigh",
            "PlGifLow",
            "PlGifSize",
        ] {
            assert!(all.contains(&format!("x:Name=\"{n}\"")), "{n} missing");
        }
    }
}
