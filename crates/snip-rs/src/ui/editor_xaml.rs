//! Markup for the editor: the ink toolbar (middle of the top bar), the
//! command bar (right of the top bar) and the canvas area with its floating
//! toolbars. Written from measurements of the original (see
//! docs/decisions/editor.md); nothing here is taken from its files.

use super::markup::{esc, glyph, NS};
use crate::strings::{tr, S};

pub const FONT: &str = "Segoe Fluent Icons,Segoe MDL2 Assets";

/// Colours of the pen, outline and text palettes (name, RGB).
pub const PALETTE: [(S, u32); 30] = [
    (S::ColBlack, 0x000000),
    (S::ColDarkGray, 0x58595B),
    (S::ColGray, 0x808285),
    (S::ColSilver, 0xA7A9AC),
    (S::ColIronGray, 0xD1D3D4),
    (S::ColWhite, 0xFFFFFF),
    (S::ColRed, 0xE81224),
    (S::ColRedOrange, 0xF7630C),
    (S::ColOrange, 0xFF8C00),
    (S::ColGold, 0xFCE100),
    (S::ColYellow, 0xFFF100),
    (S::ColGrassGreen, 0x6CCB5F),
    (S::ColGreen, 0x16C60C),
    (S::ColDarkGreen, 0x0B6A0B),
    (S::ColTeal, 0x00B7C3),
    (S::ColBlue, 0x0078D4),
    (S::ColIndigo, 0x4F4BD9),
    (S::ColViolet, 0x886CE4),
    (S::ColPurple, 0x744DA9),
    (S::ColMagenta, 0xE3008C),
    (S::ColBeige, 0xE2C9A5),
    (S::ColLightBrown, 0xCA8A5D),
    (S::ColBrown, 0x8E562E),
    (S::ColDarkBrown, 0x5C3A1E),
    (S::ColPastelYellow, 0xFDE99F),
    (S::ColPastelGreen, 0xC6E6A6),
    (S::ColPastelBlue, 0x99D9EA),
    (S::ColPastelPurple, 0xC9B8E8),
    (S::ColPastelPink, 0xF4B4D0),
    (S::ColPastelOrange, 0xFBC79D),
];

/// Highlighter colours.
pub const HIGHLIGHTS: [(S, u32); 10] = [
    (S::ColYellow, 0xFFFF00),
    (S::ColGreen, 0x66FF00),
    (S::ColPastelBlue, 0x00FFFF),
    (S::ColTeal, 0x00B7C3),
    (S::ColMagenta, 0xFF00FF),
    (S::ColPastelPink, 0xFF99CC),
    (S::ColRedOrange, 0xF7630C),
    (S::ColOrange, 0xFF8C00),
    (S::ColGray, 0xA7A9AC),
    (S::ColViolet, 0x886CE4),
];

pub const EMOJI: [(S, &str); 18] = [
    (S::EmoThumbsUp, "\u{1F44D}"),
    (S::EmoThumbsDown, "\u{1F44E}"),
    (S::EmoHeart, "\u{2764}\u{FE0F}"),
    (S::EmoFire, "\u{1F525}"),
    (S::EmoStar, "\u{2B50}"),
    (S::EmoCheck, "\u{2705}"),
    (S::EmoCross, "\u{274C}"),
    (S::EmoClap, "\u{1F44F}"),
    (S::EmoEyes, "\u{1F440}"),
    (S::EmoJoy, "\u{1F602}"),
    (S::EmoSob, "\u{1F62D}"),
    (S::EmoOpenMouth, "\u{1F62E}"),
    (S::EmoSmile, "\u{1F642}"),
    (S::EmoFrown, "\u{1F641}"),
    (S::EmoHeartEyes, "\u{1F60D}"),
    (S::EmoRaisedHands, "\u{1F64C}"),
    (S::Emo100, "\u{1F4AF}"),
    (S::EmoQuestion, "\u{2753}"),
];

pub const FONTS: [&str; 12] = [
    "Segoe UI",
    "Arial",
    "Calibri",
    "Cambria",
    "Comic Sans MS",
    "Consolas",
    "Courier New",
    "Georgia",
    "Segoe Print",
    "Segoe Script",
    "Times New Roman",
    "Verdana",
];

pub const FONT_SIZES: [u32; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 60, 72, 96];

pub fn tip(text: &str) -> String {
    format!(
        r#"ToolTipService.ToolTip="{0}" AutomationProperties.Name="{0}""#,
        esc(text)
    )
}

pub fn icon(cp: u32, size: u32) -> String {
    format!(
        r#"<FontIcon Glyph="{}" FontSize="{size}" FontFamily="{FONT}"/>"#,
        glyph(cp)
    )
}

fn hex(c: u32) -> String {
    format!("#FF{c:06X}")
}

/// The ring around the selected swatch, named `name` (hidden at first).
fn ring(name: &str) -> String {
    format!(
        r#"<Border x:Name="{name}" Visibility="Collapsed" Width="36" Height="36" CornerRadius="18" BorderThickness="2" BorderBrush="{{ThemeResource TextFillColorPrimaryBrush}}"/>"#
    )
}

/// A grid of colour swatches named `{prefix}{i}`, six per row.
fn swatches(prefix: &str, colors: &[(S, u32)], transparent: bool) -> String {
    let mut out = String::from(r#"<Grid ColumnSpacing="4" RowSpacing="4">"#);
    let n = colors.len() + transparent as usize;
    out += "<Grid.ColumnDefinitions>";
    for _ in 0..6 {
        out += r#"<ColumnDefinition Width="40"/>"#;
    }
    out += "</Grid.ColumnDefinitions><Grid.RowDefinitions>";
    for _ in 0..n.div_ceil(6) {
        out += r#"<RowDefinition Height="40"/>"#;
    }
    out += "</Grid.RowDefinitions>";
    let mut i = 0;
    if transparent {
        out += &format!(
            r#"<Button x:Name="{prefix}T" Width="40" Height="40" Padding="0" CornerRadius="20" Background="Transparent" BorderThickness="0" {t}><Grid Width="36" Height="36">{ring}<Grid Width="28" Height="28"><Border CornerRadius="14" BorderThickness="1" BorderBrush="{{ThemeResource ControlStrongStrokeColorDefaultBrush}}"/><Line X1="6" Y1="22" X2="22" Y2="6" StrokeThickness="1.5" Stroke="&#x23;FFE81224"/></Grid></Grid></Button>"#,
            ring = ring(&format!("{prefix}TR")),
            t = tip(tr(S::EdTransparent))
        );
        i = 1;
    }
    for (k, (name, c)) in colors.iter().enumerate() {
        let (r, col) = (i / 6, i % 6);
        out += &format!(
            r#"<Button x:Name="{prefix}{k}" Grid.Row="{r}" Grid.Column="{col}" Width="40" Height="40" Padding="0" CornerRadius="20" Background="Transparent" BorderThickness="0" {t}><Grid Width="36" Height="36">{ring}<Border Width="28" Height="28" CornerRadius="14" Background="{bg}" BorderThickness="1" BorderBrush="{{ThemeResource ControlStrokeColorDefaultBrush}}"/></Grid></Button>"#,
            ring = ring(&format!("{prefix}{k}R")),
            t = tip(tr(*name)),
            bg = hex(*c)
        );
        i += 1;
    }
    out + "</Grid>"
}

/// A 40x40 tool button with a selection frame and a flyout chevron.
fn tool(name: &str, tip_text: &str, content: &str, chevron: bool) -> String {
    let chev = if chevron {
        format!(
            r#"<FontIcon x:Name="{name}Chev" Visibility="Collapsed" Glyph="{}" FontSize="8" FontFamily="{FONT}" HorizontalAlignment="Right" VerticalAlignment="Bottom" Margin="0,0,3,3"/>"#,
            glyph(0xE70D)
        )
    } else {
        String::new()
    };
    format!(
        r#"<Button x:Name="{name}" Width="36" Height="36" Margin="2,0,2,0" Padding="0" Background="Transparent" BorderThickness="0" CornerRadius="4" {t}>
  <Grid Width="36" Height="36">
    <Border x:Name="{name}Sel" Visibility="Collapsed" CornerRadius="4" BorderThickness="1" Background="{{ThemeResource SubtleFillColorSecondaryBrush}}" BorderBrush="{{ThemeResource AccentFillColorDefaultBrush}}"/>
    {content}
    {chev}
  </Grid>
</Button>"#,
        t = tip(tip_text)
    )
}

fn sep() -> String {
    r#"<Rectangle Width="1" Height="24" Margin="6,0,6,0" VerticalAlignment="Center" Fill="{ThemeResource DividerStrokeColorDefaultBrush}"/>"#.to_string()
}

/// The ink toolbar in the middle of the top bar.
pub fn ink_bar() -> String {
    let pen = format!(
        r#"<Grid HorizontalAlignment="Center" VerticalAlignment="Center"><FontIcon x:Name="EdPenFill" Glyph="{}" FontSize="20" FontFamily="{FONT}" Foreground="&#x23;FFE81224"/><FontIcon Glyph="{}" FontSize="20" FontFamily="{FONT}"/></Grid>"#,
        glyph(0xE88F),
        glyph(0xE76D)
    );
    let hl = format!(
        r#"<Grid HorizontalAlignment="Center" VerticalAlignment="Center"><FontIcon x:Name="EdHlFill" Glyph="{}" FontSize="20" FontFamily="{FONT}" Foreground="&#x23;FFFFFF00"/><FontIcon Glyph="{}" FontSize="20" FontFamily="{FONT}"/></Grid>"#,
        glyph(0xE891),
        glyph(0xE7E6)
    );
    let eraser = format!(
        r#"<FontIcon Glyph="{}" FontSize="20" FontFamily="{FONT}"/>"#,
        glyph(0xE75C)
    );
    // Circle at the top left over a square at the bottom right, as in the
    // original's shapes icon.
    let shapes = format!(
        r#"<Grid Width="20" Height="20"><FontIcon Glyph="{}" FontSize="13" FontFamily="{FONT}" HorizontalAlignment="Right" VerticalAlignment="Bottom"/><FontIcon Glyph="{}" FontSize="13" FontFamily="{FONT}" HorizontalAlignment="Left" VerticalAlignment="Top"/></Grid>"#,
        glyph(0xE739),
        glyph(0xEA3A)
    );
    let text = format!(
        r#"<FontIcon Glyph="{}" FontSize="18" FontFamily="{FONT}"/>"#,
        glyph(0xE8D2)
    );
    let crop = format!(
        r#"<FontIcon Glyph="{}" FontSize="18" FontFamily="{FONT}"/>"#,
        glyph(0xE7A8)
    );
    let scan = format!(
        r#"<Grid><FontIcon Glyph="{}" FontSize="18" FontFamily="{FONT}"/><FontIcon Glyph="{}" FontSize="9" FontFamily="{FONT}"/></Grid>"#,
        glyph(0xF1A2),
        glyph(0xE8E4)
    );
    let pen_fly = format!(
        r#"<FlyoutBase.AttachedFlyout><Flyout x:Name="EdPenFlyout" Placement="Bottom"><StackPanel Spacing="8"><TextBlock Text="{color}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/>{sw}<TextBlock Text="{size}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/><Slider x:Name="EdPenSize" Minimum="1" Maximum="24" StepFrequency="1" Value="4"/></StackPanel></Flyout></FlyoutBase.AttachedFlyout>"#,
        color = esc(tr(S::EdColor)),
        size = esc(tr(S::EdSize)),
        sw = swatches("EdPenC", &PALETTE, false)
    );
    let hl_fly = format!(
        r#"<FlyoutBase.AttachedFlyout><Flyout x:Name="EdHlFlyout" Placement="Bottom"><StackPanel Spacing="8"><TextBlock Text="{color}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/>{sw}<TextBlock Text="{size}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/><Slider x:Name="EdHlSize" Minimum="4" Maximum="40" StepFrequency="1" Value="20"/></StackPanel></Flyout></FlyoutBase.AttachedFlyout>"#,
        color = esc(tr(S::EdColor)),
        size = esc(tr(S::EdSize)),
        sw = swatches("EdHlC", &HIGHLIGHTS, false)
    );
    let er_fly = format!(
        r#"<FlyoutBase.AttachedFlyout><MenuFlyout x:Name="EdEraserFlyout" Placement="Bottom"><MenuFlyoutItem x:Name="EdEraseAll" Text="{}"><MenuFlyoutItem.Icon>{}</MenuFlyoutItem.Icon></MenuFlyoutItem></MenuFlyout></FlyoutBase.AttachedFlyout>"#,
        esc(tr(S::EdEraseAll)),
        icon(0xE74D, 16)
    );
    let with_fly = |b: String, fly: &str| {
        b.replacen(
            "<Grid Width=\"36\" Height=\"36\">",
            &format!("{fly}<Grid Width=\"36\" Height=\"36\">"),
            1,
        )
    };
    format!(
        r#"<StackPanel {NS} x:Name="EdInkBar" Orientation="Horizontal" VerticalAlignment="Center" HorizontalAlignment="Center" Spacing="0">
<StackPanel.Resources><SolidColorBrush x:Key="ButtonBackgroundDisabled" Color="Transparent"/><SolidColorBrush x:Key="ButtonBorderBrushDisabled" Color="Transparent"/></StackPanel.Resources>
{pen}{hl}{eraser}{shapes}{text}{sep1}{crop}{scan}{sep2}
<Button x:Name="EdUndo" Width="34" Height="36" Margin="1,0,0,0" Padding="0" Background="Transparent" BorderThickness="0" IsEnabled="False" {undo}>{undo_i}</Button>
<Button x:Name="EdRedo" Width="34" Height="36" Margin="1,0,0,0" Padding="0" Background="Transparent" BorderThickness="0" IsEnabled="False" {redo}>{redo_i}</Button>
</StackPanel>"#,
        pen = with_fly(tool("EdPen", tr(S::EdPen), &pen, true), &pen_fly),
        hl = with_fly(tool("EdHl", tr(S::EdHighlighter), &hl, true), &hl_fly),
        eraser = with_fly(tool("EdEraser", tr(S::EdEraser), &eraser, true), &er_fly),
        shapes = tool("EdShapes", tr(S::EdShapes), &shapes, false),
        text = tool("EdText", tr(S::EdAddText), &text, false),
        sep1 = sep(),
        crop = tool("EdCrop", tr(S::EdCrop), &crop, false),
        scan = tool("EdScan", tr(S::EdScanText), &scan, false),
        sep2 = sep().replace("6,0,6,0", "5,0,5,0"),
        undo = tip(tr(S::EdUndo)),
        redo = tip(tr(S::EdRedo)),
        undo_i = icon(0xE7A7, 16),
        redo_i = icon(0xE7A6, 16),
    )
}

fn menu_item(name: &str, text: &str, cp: u32, keys: &str) -> String {
    let k = if keys.is_empty() {
        String::new()
    } else {
        format!(r#" KeyboardAcceleratorTextOverride="{}""#, esc(keys))
    };
    let ic = if cp == 0 {
        String::new()
    } else {
        format!(
            "<MenuFlyoutItem.Icon>{}</MenuFlyoutItem.Icon>",
            icon(cp, 16)
        )
    };
    format!(
        r#"<MenuFlyoutItem x:Name="{name}" Text="{}"{k}>{ic}</MenuFlyoutItem>"#,
        esc(text)
    )
}

/// The command bar at the right of the top bar.
pub fn command_bar() -> String {
    let subtle = r#"Width="36" Height="36" Margin="2,0,2,0" Padding="0" Background="Transparent" BorderThickness="0""#;
    format!(
        r#"<StackPanel {NS} x:Name="EdCmdBar" Orientation="Horizontal" VerticalAlignment="Center" Spacing="0">
<Button x:Name="EdPaint" MinWidth="36" MaxWidth="174" Height="36" Margin="2,0,2,0" Padding="12,0,9,0" Background="Transparent" BorderThickness="0" {paint_tip}>
  <StackPanel Orientation="Horizontal" Spacing="8">{paint_i}<TextBlock x:Name="EdPaintText" Text="{paint}" VerticalAlignment="Center"/></StackPanel>
</Button>
<Button x:Name="EdSave" {subtle} {save_tip}>{save_i}</Button>
<Button x:Name="EdCopy" {subtle} {copy_tip}>{copy_i}</Button>
<Button x:Name="EdShare" {subtle} {share_tip}>{share_i}</Button>
<Rectangle Width="1" Height="24" Margin="7,0,7,0" VerticalAlignment="Center" Fill="{{ThemeResource DividerStrokeColorDefaultBrush}}"/>
<Button x:Name="EdMore" Width="36" Height="36" Margin="2,0,8,0" Padding="0" Background="Transparent" BorderThickness="0" {more_tip}>{more_i}
  <Button.Flyout><MenuFlyout Placement="BottomEdgeAlignedRight">
    <MenuFlyoutSubItem Text="{zoom}"><MenuFlyoutSubItem.Icon>{zoom_i}</MenuFlyoutSubItem.Icon>
      {z100}{zin}{zout}{zfit}
    </MenuFlyoutSubItem>
    {ruler}{protractor}{visual}
    <MenuFlyoutSeparator/>
    {open}{folder}{print}
    <MenuFlyoutSeparator/>
    {settings}
  </MenuFlyout></Button.Flyout>
</Button>
</StackPanel>"#,
        paint_tip = tip(tr(S::EdEditInPaint)),
        paint_i = icon(0xE790, 16),
        paint = esc(tr(S::EdEditInPaint)),
        save_tip = tip(tr(S::EdSaveTip)),
        save_i = icon(0xE74E, 16),
        copy_tip = tip(tr(S::EdCopyTip)),
        copy_i = icon(0xE8C8, 16),
        share_tip = tip(tr(S::EdShare)),
        share_i = icon(0xE72D, 16),
        more_tip = tip(tr(S::MoreOptions)),
        more_i = icon(0xE712, 16),
        zoom = esc(tr(S::EdZoom)),
        zoom_i = icon(0xE8A3, 16),
        z100 = menu_item("EdZoom100", tr(S::EdZoom100), 0, "Ctrl+0"),
        zin = menu_item("EdZoomIn", tr(S::EdZoomIn), 0, "Ctrl+Plus"),
        zout = menu_item("EdZoomOut", tr(S::EdZoomOut), 0, "Ctrl+Minus"),
        zfit = menu_item("EdZoomFit", tr(S::EdFit), 0, "Ctrl+1"),
        ruler = menu_item("EdRuler", tr(S::EdShowRuler), 0xECC6, "Ctrl+R"),
        protractor = menu_item("EdProtractor", tr(S::EdProtractor), 0xF0B4, ""),
        visual = menu_item("EdVisual", tr(S::EdVisualSearch), 0xF6FA, ""),
        open = menu_item("EdOpen", tr(S::OpenFile), 0xE8E5, "Ctrl+O"),
        folder = menu_item("EdFolder", tr(S::EdOpenShotsFolder), 0xEB9F, ""),
        print = menu_item("EdPrint", tr(S::EdPrint), 0xE749, "Ctrl+P"),
        settings = menu_item("EdSettings", tr(S::Settings), 0xE713, ""),
    )
}

/// A floating toolbar at the top centre of the canvas, like the
/// original's shapes and text toolbars (radius 8, height 48, padding 3).
fn floating(name: &str, content: &str) -> String {
    format!(
        r#"<Border x:Name="{name}" Visibility="Collapsed" HorizontalAlignment="Center" VerticalAlignment="Top" Margin="0,6,0,0" Height="48" Padding="3" CornerRadius="8" BorderThickness="1" Background="{{ThemeResource AcrylicInAppFillColorDefaultBrush}}" BorderBrush="{{ThemeResource SurfaceStrokeColorFlyoutBrush}}"><StackPanel Orientation="Horizontal" VerticalAlignment="Center" Spacing="0">{content}</StackPanel></Border>"#
    )
}

fn color_drop(
    name: &str,
    tip_text: &str,
    cp: u32,
    title: &str,
    colors: &[(S, u32)],
    transparent: bool,
    extra: &str,
) -> String {
    format!(
        r#"<muxc:DropDownButton x:Name="{name}" Height="40" Padding="8,0,8,0" Background="Transparent" BorderThickness="0" {t}>
  <Grid Width="20" Height="24"><FontIcon Glyph="{g}" FontSize="16" FontFamily="{FONT}" VerticalAlignment="Top"/><Rectangle x:Name="{name}Bar" Height="4" VerticalAlignment="Bottom" RadiusX="1" RadiusY="1" Fill="&#x23;FFE81224" Stroke="{{ThemeResource ControlStrokeColorDefaultBrush}}" StrokeThickness="0.5"/></Grid>
  <muxc:DropDownButton.Flyout><Flyout Placement="Bottom"><StackPanel Width="264" Spacing="8"><TextBlock Text="{title}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/>{sw}{extra}</StackPanel></Flyout></muxc:DropDownButton.Flyout>
</muxc:DropDownButton>"#,
        t = tip(tip_text),
        g = glyph(cp),
        title = esc(title),
        sw = swatches(&format!("{name}C"), colors, transparent)
    )
}

fn small_tool(name: &str, tip_text: &str, cp: u32) -> String {
    tool(
        name,
        tip_text,
        &format!(
            r#"<FontIcon Glyph="{}" FontSize="16" FontFamily="{FONT}"/>"#,
            glyph(cp)
        ),
        false,
    )
}

pub fn shapes_bar() -> String {
    let emoji: String = EMOJI
        .iter()
        .enumerate()
        .map(|(i, (name, e))| {
            format!(
                r#"<Button x:Name="EdEmoji{i}" Grid.Row="{r}" Grid.Column="{c}" Width="40" Height="40" Padding="0" Background="Transparent" BorderThickness="0" {t}><TextBlock Text="{e}" FontFamily="Segoe UI Emoji" FontSize="20" HorizontalAlignment="Center"/></Button>"#,
                r = i / 6,
                c = i % 6,
                t = tip(tr(*name))
            )
        })
        .collect();
    let emoji_btn = format!(
        r#"<Button x:Name="EdEmoji" Width="40" Height="40" Padding="0" Background="Transparent" BorderThickness="0" {t}>{i}<Button.Flyout><Flyout x:Name="EdEmojiFlyout" Placement="Bottom"><Grid Width="240"><Grid.ColumnDefinitions><ColumnDefinition/><ColumnDefinition/><ColumnDefinition/><ColumnDefinition/><ColumnDefinition/><ColumnDefinition/></Grid.ColumnDefinitions><Grid.RowDefinitions><RowDefinition/><RowDefinition/><RowDefinition/></Grid.RowDefinitions>{emoji}</Grid></Flyout></Button.Flyout></Button>"#,
        t = tip(tr(S::EdEmoji)),
        i = icon(0xE76E, 16)
    );
    let opacity = |n: &str| {
        format!(
            r#"<TextBlock Text="{}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/><Slider x:Name="{n}" Minimum="1" Maximum="100" StepFrequency="1" Value="100"/>"#,
            esc(tr(S::EdOpacity))
        )
    };
    let thickness = format!(
        r#"<TextBlock Text="{}" Style="{{ThemeResource BodyStrongTextBlockStyle}}"/><Slider x:Name="EdOutlineWidth" Minimum="1" Maximum="24" StepFrequency="1" Value="4"/>"#,
        esc(tr(S::EdThickness))
    );
    let content = format!(
        "{emoji_btn}{s1}{rect}{oval}{line}{arrow}{s2}{fill}{outline}",
        s1 = sep(),
        rect = small_tool("EdShapeRect", tr(S::EdSquare), 0xE739),
        oval = small_tool("EdShapeOval", tr(S::EdOval), 0xEA3A),
        line = small_tool("EdShapeLine", tr(S::EdLine), 0xE738),
        arrow = small_tool("EdShapeArrow", tr(S::EdArrow), 0xF0AF),
        s2 = sep(),
        fill = color_drop(
            "EdFill",
            tr(S::EdFill),
            0xE91F,
            tr(S::EdFill),
            &PALETTE,
            true,
            &opacity("EdFillOpacity")
        ),
        outline = color_drop(
            "EdOutline",
            tr(S::EdOutline),
            0xEA3A,
            tr(S::EdOutline),
            &PALETTE,
            false,
            &format!("{}{thickness}", opacity("EdOutlineOpacity"))
        ),
    );
    floating("EdShapesBar", &content)
}

pub fn text_bar() -> String {
    let fonts: String = FONTS
        .iter()
        .map(|f| format!(r#"<ComboBoxItem Content="{0}" FontFamily="{0}"/>"#, esc(f)))
        .collect();
    let sizes: String = FONT_SIZES
        .iter()
        .map(|s| format!(r#"<ComboBoxItem Content="{s}"/>"#))
        .collect();
    let toggle = |name: &str, t: &str, cp: u32| {
        format!(
            r#"<ToggleButton x:Name="{name}" Width="40" Height="40" Padding="0" Background="Transparent" BorderThickness="0" {tt}>{i}</ToggleButton>"#,
            tt = tip(t),
            i = icon(cp, 16)
        )
    };
    let align = format!(
        r#"<muxc:DropDownButton x:Name="EdAlign" Height="40" Padding="8,0,8,0" Background="Transparent" BorderThickness="0" {t}><FontIcon x:Name="EdAlignIcon" Glyph="{l}" FontSize="16" FontFamily="{FONT}"/><muxc:DropDownButton.Flyout><MenuFlyout Placement="Bottom">{a}{b}{c}</MenuFlyout></muxc:DropDownButton.Flyout></muxc:DropDownButton>"#,
        t = tip(tr(S::EdAlign)),
        l = glyph(0xE8E4),
        a = menu_item("EdAlignLeft", tr(S::EdAlignLeft), 0xE8E4, ""),
        b = menu_item("EdAlignCenter", tr(S::EdAlignCenter), 0xE8E3, ""),
        c = menu_item("EdAlignRight", tr(S::EdAlignRight), 0xE8E2, ""),
    );
    let content = format!(
        r#"<ComboBox x:Name="EdFontName" Width="150" Margin="4,0,4,0" VerticalAlignment="Center" {ft}>{fonts}</ComboBox><ComboBox x:Name="EdFontSize" Width="80" Margin="0,0,4,0" VerticalAlignment="Center" {fst}>{sizes}</ComboBox>{s1}{b}{i}{u}{align}{s2}{color}{hl}"#,
        ft = tip(tr(S::EdFont)),
        fst = tip(tr(S::EdFontSize)),
        s1 = sep(),
        b = toggle("EdBold", tr(S::EdBold), 0xE8DD),
        i = toggle("EdItalic", tr(S::EdItalic), 0xE8DB),
        u = toggle("EdUnderline", tr(S::EdUnderline), 0xE8DC),
        s2 = sep(),
        color = color_drop(
            "EdTextColor",
            tr(S::EdTextColor),
            0xE8D3,
            tr(S::EdTextColor),
            &PALETTE,
            false,
            ""
        ),
        hl = color_drop(
            "EdTextHl",
            tr(S::EdTextHighlight),
            0xE7E6,
            tr(S::EdTextHighlight),
            &HIGHLIGHTS,
            true,
            ""
        ),
    );
    floating("EdTextBar", &content)
}

fn crop_bar() -> String {
    let content = format!(
        r#"<Button x:Name="EdCropApply" MinWidth="84" Height="40" Margin="0,0,4,0" Style="{{ThemeResource AccentButtonStyle}}" {at}><StackPanel Orientation="Horizontal" Spacing="8">{ai}<TextBlock Text="{a}"/></StackPanel></Button><Button x:Name="EdCropCancel" MinWidth="84" Height="40" {ct}><StackPanel Orientation="Horizontal" Spacing="8">{ci}<TextBlock Text="{c}"/></StackPanel></Button>"#,
        at = tip(tr(S::EdApplyTip)),
        ai = icon(0xE73E, 16),
        a = esc(tr(S::EdApply)),
        ct = tip(tr(S::EdCancelTip)),
        ci = icon(0xE711, 16),
        c = esc(tr(S::EdCancel)),
    );
    floating("EdCropBar", &content)
}

fn actions_bar() -> String {
    let redact_icon = r#"<StackPanel Width="16" Spacing="3" VerticalAlignment="Center"><Rectangle Height="2" Fill="{ThemeResource TextFillColorPrimaryBrush}"/><Rectangle Height="4" Fill="{ThemeResource TextFillColorPrimaryBrush}"/><Rectangle Height="2" Width="10" HorizontalAlignment="Left" Fill="{ThemeResource TextFillColorPrimaryBrush}"/></StackPanel>"#;
    let content = format!(
        r#"<Button x:Name="EdCopyText" Height="40" Padding="12,0,12,0" Background="Transparent" BorderThickness="0" Margin="0,0,4,0"><StackPanel Orientation="Horizontal" Spacing="8">{ci}<TextBlock Text="{copy}"/></StackPanel></Button>
<Button x:Name="EdRedact" Height="40" Padding="12,0,8,0" Background="Transparent" BorderThickness="0"><StackPanel Orientation="Horizontal" Spacing="8">{redact_icon}<TextBlock Text="{redact}"/></StackPanel></Button>
<Button x:Name="EdRedactMore" Width="28" Height="40" Padding="0" Background="Transparent" BorderThickness="0" {more_tip}>{chev}
  <Button.Flyout><MenuFlyout Placement="BottomEdgeAlignedRight">
    <ToggleMenuFlyoutItem x:Name="EdRedactEmails" Text="{emails}" IsChecked="True"/>
    <ToggleMenuFlyoutItem x:Name="EdRedactPhones" Text="{phones}" IsChecked="True"/>
    <MenuFlyoutSeparator/>
    {remove}
  </MenuFlyout></Button.Flyout>
</Button>"#,
        ci = icon(0xE8C8, 16),
        copy = esc(tr(S::EdCopyAllText)),
        redact = esc(tr(S::EdQuickRedact)),
        more_tip = tip(tr(S::EdQuickRedactOptions)),
        chev = icon(0xE70D, 12),
        emails = esc(tr(S::EdEmails)),
        phones = esc(tr(S::EdPhones)),
        remove = menu_item("EdRedactRemove", tr(S::EdRemoveRedactions), 0, ""),
    );
    floating("EdActionsBar", &content)
}

/// The canvas area: the swap chain panel with the text box overlay,
/// scroll bars, floating toolbars, QR buttons, a notification line and the
/// host for the ink toolbar in compact layouts.
pub fn body() -> String {
    let shape_menu = format!(
        r#"<MenuFlyout x:Name="EdShapeMenu">{d}<MenuFlyoutSeparator/>{r}{l}{h}</MenuFlyout>"#,
        d = menu_item("EdMenuDelete", tr(S::EdDelete), 0xE74D, "Delete"),
        r = menu_item("EdMenuRotR", tr(S::EdRotateRight), 0xE7AD, ""),
        l = menu_item("EdMenuRotL", tr(S::EdRotateLeft), 0, ""),
        h = menu_item("EdMenuRot180", tr(S::EdRotate180), 0, ""),
    );
    let canvas_menu = format!(
        r#"<MenuFlyout x:Name="EdCanvasMenu">{s}{c}{sh}<MenuFlyoutSeparator/>{v}</MenuFlyout>"#,
        s = menu_item("EdMenuSave", tr(S::EdSaveAs), 0xE74E, "Ctrl+S"),
        c = menu_item("EdMenuCopy", tr(S::EdCopy), 0xE8C8, "Ctrl+C"),
        sh = menu_item("EdMenuShare", tr(S::EdShare), 0xE72D, ""),
        v = menu_item("EdMenuVisual", tr(S::EdVisualSearch), 0xF6FA, ""),
    );
    format!(
        r#"<Grid {NS} x:Name="EdBody">
<Grid.Resources><ResourceDictionary><ResourceDictionary.ThemeDictionaries>
  <ResourceDictionary x:Key="Dark"><SolidColorBrush x:Key="EdCanvasBg" Color="&#x23;4C3A3A3A"/><SolidColorBrush x:Key="EdCanvasBg2" Color="&#x23;4C3A3A3A"/><SolidColorBrush x:Key="EdSepStroke" Color="&#x23;14FFFFFF"/></ResourceDictionary>
  <ResourceDictionary x:Key="Light"><SolidColorBrush x:Key="EdCanvasBg" Color="&#x23;80FFFFFF"/><SolidColorBrush x:Key="EdCanvasBg2" Color="Transparent"/><SolidColorBrush x:Key="EdSepStroke" Color="&#x23;14000000"/></ResourceDictionary>
</ResourceDictionary.ThemeDictionaries></ResourceDictionary></Grid.Resources>
<Grid.RowDefinitions><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
<Border Background="{{ThemeResource EdCanvasBg2}}"/>
<Border Background="{{ThemeResource EdCanvasBg}}" BorderThickness="0,1,0,0" BorderBrush="{{ThemeResource EdSepStroke}}"/>
<SwapChainPanel x:Name="EdPanel"/>
<Grid x:Name="EdInput" Background="Transparent">
  <FlyoutBase.AttachedFlyout>{shape_menu}</FlyoutBase.AttachedFlyout>
  <Canvas x:Name="EdOverlay">
  </Canvas>
</Grid>
<Border x:Name="EdMenuAnchor" Width="1" Height="1" HorizontalAlignment="Left" VerticalAlignment="Top" IsHitTestVisible="False"><FlyoutBase.AttachedFlyout>{canvas_menu}</FlyoutBase.AttachedFlyout></Border>
<ScrollBar x:Name="EdHScroll" Orientation="Horizontal" IndicatorMode="MouseIndicator" VerticalAlignment="Bottom" Margin="0,0,12,0" Visibility="Collapsed"/>
<ScrollBar x:Name="EdVScroll" Orientation="Vertical" IndicatorMode="MouseIndicator" HorizontalAlignment="Right" Margin="0,0,0,12" Visibility="Collapsed"/>
{shapes}
{text}
{crop}
{actions}
<StackPanel x:Name="EdQrBar" Orientation="Horizontal" Spacing="8" HorizontalAlignment="Center" VerticalAlignment="Bottom" Margin="0,0,0,16" Visibility="Collapsed"/>
<Border x:Name="EdToast" Visibility="Collapsed" HorizontalAlignment="Center" VerticalAlignment="Bottom" Margin="0,0,0,64" Padding="16,10,16,10" CornerRadius="8" BorderThickness="1" Background="{{ThemeResource AcrylicInAppFillColorDefaultBrush}}" BorderBrush="{{ThemeResource SurfaceStrokeColorFlyoutBrush}}"><TextBlock x:Name="EdToastText" TextWrapping="Wrap" MaxWidth="480"/></Border>
<Grid x:Name="EdCompact" Grid.Row="1" Height="56" Visibility="Collapsed" BorderThickness="0,1,0,0" BorderBrush="{{ThemeResource CardStrokeColorDefaultBrush}}"/>
</Grid>"#,
        shapes = shapes_bar(),
        text = text_bar(),
        crop = crop_bar(),
        actions = actions_bar(),
    )
}

/// The text box used to type into a text annotation. Its focus and hover
/// looks are made transparent and its text keeps the annotation colour.
pub fn text_box(rgb: u32) -> String {
    let c = format!("&#x23;FF{rgb:06X}");
    let clear = [
        "TextControlBackground",
        "TextControlBackgroundPointerOver",
        "TextControlBackgroundFocused",
        "TextControlBorderBrush",
        "TextControlBorderBrushPointerOver",
        "TextControlBorderBrushFocused",
    ]
    .iter()
    .map(|k| format!(r#"<SolidColorBrush x:Key="{k}" Color="Transparent"/>"#))
    .collect::<String>();
    format!(
        r#"<TextBox {NS} AcceptsReturn="True" TextWrapping="Wrap" BorderThickness="0" Padding="0" MinHeight="0" MinWidth="0" Background="Transparent" IsSpellCheckEnabled="False" Foreground="{c}"><TextBox.Resources>{clear}<SolidColorBrush x:Key="TextControlForeground" Color="{c}"/><SolidColorBrush x:Key="TextControlForegroundPointerOver" Color="{c}"/><SolidColorBrush x:Key="TextControlForegroundFocused" Color="{c}"/></TextBox.Resources></TextBox>"#
    )
}

/// A QR code button: the main action, with a menu for copying.
pub fn qr_button(i: usize, label: &str, copy: &str) -> String {
    format!(
        r#"<Button {NS} x:Name="EdQr{i}" Style="{{ThemeResource AccentButtonStyle}}" Height="36"><StackPanel Orientation="Horizontal" Spacing="8">{qi}<TextBlock Text="{l}" MaxWidth="320" TextTrimming="CharacterEllipsis"/>{chev}</StackPanel>
<Button.Flyout><MenuFlyout Placement="Top">{open}{copy}</MenuFlyout></Button.Flyout></Button>"#,
        qi = icon(0xED14, 16),
        l = esc(label),
        chev = icon(0xE70D, 10),
        open = menu_item(&format!("EdQrOpen{i}"), label, 0, ""),
        copy = menu_item(&format!("EdQrCopy{i}"), copy, 0xE8C8, ""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The markup is well formed: every element that opens also closes.
    fn balanced(x: &str) {
        let mut stack: Vec<String> = Vec::new();
        let mut rest = x;
        while let Some(i) = rest.find('<') {
            rest = &rest[i + 1..];
            let end = rest.find('>').unwrap();
            let tag = &rest[..end];
            rest = &rest[end + 1..];
            if tag.starts_with('!') || tag.starts_with('?') {
                continue;
            }
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '/')
                .collect();
            if tag.starts_with('/') {
                assert_eq!(stack.pop().as_deref(), Some(name.as_str()), "close {name}");
            } else if !tag.ends_with('/') {
                stack.push(name);
            }
        }
        assert!(stack.is_empty(), "unclosed {stack:?}");
    }

    #[test]
    fn markup_is_balanced() {
        balanced(&ink_bar());
        balanced(&command_bar());
        balanced(&body());
        balanced(&qr_button(0, "Open link", "Copy link"));
        balanced(&text_box(0xE81224));
    }

    /// Every element the code looks up by name exists in the markup.
    #[test]
    fn named_elements_exist() {
        let all = format!("{}{}{}", ink_bar(), command_bar(), body());
        for n in [
            "EdActionsBar",
            "EdAlignCenter",
            "EdAlignIcon",
            "EdAlignLeft",
            "EdAlignRight",
            "EdBold",
            "EdCanvasMenu",
            "EdCompact",
            "EdCopy",
            "EdCopyText",
            "EdCrop",
            "EdCropApply",
            "EdCropBar",
            "EdCropCancel",
            "EdEmojiFlyout",
            "EdEraseAll",
            "EdEraser",
            "EdEraserChev",
            "EdFillBar",
            "EdFillC",
            "EdFillOpacity",
            "EdFolder",
            "EdFontName",
            "EdFontSize",
            "EdHScroll",
            "EdHl",
            "EdHlC",
            "EdHlChev",
            "EdHlFill",
            "EdHlSize",
            "EdInput",
            "EdItalic",
            "EdMenuCopy",
            "EdMenuDelete",
            "EdMenuRot180",
            "EdMenuRotL",
            "EdMenuRotR",
            "EdMenuSave",
            "EdMenuShare",
            "EdMenuVisual",
            "EdOpen",
            "EdOutlineBar",
            "EdOutlineC",
            "EdOutlineOpacity",
            "EdOutlineWidth",
            "EdOverlay",
            "EdPaint",
            "EdPaintText",
            "EdPanel",
            "EdPen",
            "EdPenC",
            "EdPenChev",
            "EdPenFill",
            "EdPenSize",
            "EdPrint",
            "EdProtractor",
            "EdQrBar",
            "EdRedact",
            "EdRedactEmails",
            "EdRedactPhones",
            "EdRedactRemove",
            "EdRedo",
            "EdRuler",
            "EdSave",
            "EdScan",
            "EdSettings",
            "EdShapeArrow",
            "EdShapeLine",
            "EdShapeMenu",
            "EdShapeOval",
            "EdShapeRect",
            "EdShapes",
            "EdShapesBar",
            "EdShare",
            "EdText",
            "EdTextBar",
            "EdTextColorBar",
            "EdTextColorC",
            "EdTextHlBar",
            "EdTextHlC",
            "EdToast",
            "EdToastText",
            "EdUnderline",
            "EdUndo",
            "EdVScroll",
            "EdVisual",
            "EdZoom100",
            "EdZoomFit",
            "EdZoomIn",
            "EdZoomOut",
        ] {
            assert!(all.contains(&format!("x:Name=\"{n}")), "{n} missing");
        }
    }

    /// The tool flyouts are attached inside their own buttons.
    #[test]
    fn tool_flyouts_attached() {
        let bar = ink_bar();
        for (button, fly) in [
            ("EdPen", "EdPenFlyout"),
            ("EdHl", "EdHlFlyout"),
            ("EdEraser", "EdEraserFlyout"),
        ] {
            let start = bar.find(&format!("<Button x:Name=\"{button}\"")).unwrap();
            let end = start + bar[start..].find("</Button>").unwrap();
            let f = bar.find(&format!("x:Name=\"{fly}\"")).unwrap();
            assert!(f > start && f < end, "{fly} not inside {button}");
        }
    }
}
