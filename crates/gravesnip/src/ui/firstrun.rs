//! First run: Windows does not let an app make itself the handler for
//! Win+Shift+S, so we explain the one choice the user has to make and open
//! the right Settings page. Shown once, never at sign-in.

use super::markup::{esc, glyph, load, on_click, NS};
use crate::strings::{tr, S};
use gravesnip_xaml as x;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
use windows_core::Interface;

static WIN: AtomicIsize = AtomicIsize::new(0);

fn close() {
    let h = WIN.swap(0, Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn xaml() -> String {
    format!(
        r#"<Grid {NS} Background="Transparent" Padding="24,20,24,24">
<Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="*"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
<StackPanel Orientation="Horizontal" Spacing="12">
  <FontIcon Glyph="{icon}" FontSize="24" FontFamily="Segoe Fluent Icons,Segoe MDL2 Assets" Foreground="{{ThemeResource AccentTextFillColorPrimaryBrush}}"/>
  <TextBlock Text="{title}" FontSize="20" FontWeight="SemiBold" TextWrapping="Wrap" VerticalAlignment="Center" MaxWidth="420"/>
</StackPanel>
<StackPanel Grid.Row="1" Margin="0,16,0,0" Spacing="12">
  <TextBlock Text="{body}" TextWrapping="Wrap" FontSize="14"/>
  <TextBlock Text="{steps}" TextWrapping="Wrap" FontSize="14" Foreground="{{ThemeResource TextFillColorSecondaryBrush}}"/>
</StackPanel>
<StackPanel Grid.Row="2" Orientation="Horizontal" HorizontalAlignment="Right" Spacing="8">
  <Button x:Name="Open" Content="{open}" Style="{{ThemeResource AccentButtonStyle}}" MinWidth="120"/>
  <Button x:Name="Later" Content="{later}" MinWidth="120"/>
</StackPanel>
</Grid>"#,
        icon = glyph(0xF407),
        title = esc(tr(S::FirstRunTitle)),
        body = esc(tr(S::FirstRunBody)),
        steps = esc(tr(S::FirstRunSteps)),
        open = esc(tr(S::FirstRunOpen)),
        later = esc(tr(S::FirstRunLater)),
    )
}

/// Shows the prompt if we are not the handler yet and it was never shown.
pub fn maybe_show() {
    let s = crate::app::settings();
    if s.handler_prompt_done
        || crate::registration::is_default_handler()
        || WIN.load(Ordering::SeqCst) != 0
    {
        return;
    }
    let Ok(root) = load(&xaml()) else { return };
    super::set_theme(&root, super::is_dark());
    on_click(&root, "Open", || {
        crate::registration::open_default_apps_page();
        crate::app::update_settings(|s| s.handler_prompt_done = true);
        close();
    });
    on_click(&root, "Later", || {
        crate::app::update_settings(|s| s.handler_prompt_done = true);
        close();
    });
    let Ok(el) = root.cast::<x::UIElement>() else {
        return;
    };
    if let Ok(h) = super::create_window(tr(S::AppName), &el, (520, 300), (420, 260)) {
        WIN.store(h.0 as isize, Ordering::SeqCst);
        super::on_close(h, || {
            WIN.store(0, Ordering::SeqCst);
            true
        });
        super::show(h);
    }
}
