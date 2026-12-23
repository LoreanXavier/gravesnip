//! Small helpers for XAML written as text: escaping, loading, finding named
//! elements and wiring their events. Event handlers must be Send + Sync, so
//! they capture plain data and look UI objects up again when they run.

use gravesnip_xaml as x;
use windows_core::Interface;

pub const NS: &str = r#"xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" xmlns:muxc="using:Microsoft.UI.Xaml.Controls""#;

/// Escapes text for use inside a XAML attribute or element.
pub fn esc(s: &str) -> String {
    // A leading '{' would start a markup extension; "{}" escapes it.
    let mut o = String::with_capacity(s.len() + 2);
    if s.starts_with('{') {
        o.push_str("{}");
    }
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
    o
}

/// A glyph from Segoe Fluent Icons as a XAML character reference.
pub fn glyph(cp: u32) -> String {
    format!("&#x{cp:X};")
}

pub fn load(xaml: &str) -> windows_core::Result<x::FrameworkElement> {
    x::XamlReader::Load(xaml)?.cast()
}

pub fn find<T: Interface>(root: &x::FrameworkElement, name: &str) -> Option<T> {
    root.FindName(name).ok()?.cast().ok()
}

pub fn on_click(root: &x::FrameworkElement, name: &str, f: impl Fn() + Send + Sync + 'static) {
    if let Some(b) = find::<x::ButtonBase>(root, name) {
        if let Ok(r) = b.Click(move |_, _| f()) {
            r.forget();
        }
    } else if let Some(m) = find::<x::MenuFlyoutItem>(root, name) {
        // MenuFlyoutItem is not a ButtonBase (MenuFlyoutItemBase : Control),
        // so buttons alone would never wire menu rows like OpenSettings.
        if let Ok(r) = m.Click(move |_, _| f()) {
            r.forget();
        }
    }
}

pub fn on_toggled(
    root: &x::FrameworkElement,
    name: &str,
    f: impl Fn(bool) + Send + Sync + 'static,
) {
    if let Some(t) = find::<x::ToggleSwitch>(root, name) {
        if let Ok(r) = t.Toggled(move |s, _| {
            if let Some(t) = s.as_ref().and_then(|s| s.cast::<x::ToggleSwitch>().ok()) {
                f(t.IsOn().unwrap_or(false));
            }
        }) {
            r.forget();
        }
    }
}

pub fn on_checked(root: &x::FrameworkElement, name: &str, f: impl Fn() + Send + Sync + 'static) {
    if let Some(t) = find::<x::ToggleButton>(root, name) {
        if let Ok(r) = t.Checked(move |_, _| f()) {
            r.forget();
        }
    }
}

pub fn on_selection(
    root: &x::FrameworkElement,
    name: &str,
    f: impl Fn(i32) + Send + Sync + 'static,
) {
    if let Some(c) = find::<x::Selector>(root, name) {
        if let Ok(r) = c.SelectionChanged(move |s, _| {
            if let Some(c) = s.as_ref().and_then(|s| s.cast::<x::Selector>().ok()) {
                f(c.SelectedIndex().unwrap_or(-1));
            }
        }) {
            r.forget();
        }
    }
}

pub fn on_value(root: &x::FrameworkElement, name: &str, f: impl Fn(f64) + Send + Sync + 'static) {
    if let Some(c) = find::<x::RangeBase>(root, name) {
        if let Ok(r) = c.ValueChanged(move |_, a| {
            if let Some(a) = a.as_ref() {
                f(a.NewValue().unwrap_or(0.0));
            }
        }) {
            r.forget();
        }
    }
}

pub fn set_text(root: &x::FrameworkElement, name: &str, text: &str) {
    if let Some(t) = find::<x::TextBlock>(root, name) {
        let _ = t.SetText(text);
    }
}

pub fn set_visible(root: &x::FrameworkElement, name: &str, visible: bool) {
    if let Some(e) = find::<x::UIElement>(root, name) {
        let _ = e.SetVisibility(if visible {
            x::Visibility::Visible
        } else {
            x::Visibility::Collapsed
        });
    }
}

pub fn set_enabled(root: &x::FrameworkElement, name: &str, enabled: bool) {
    if let Some(c) = find::<x::Control>(root, name) {
        let _ = c.SetIsEnabled(enabled);
    }
}

pub fn set_on(root: &x::FrameworkElement, name: &str, on: bool) {
    if let Some(t) = find::<x::ToggleSwitch>(root, name) {
        let _ = t.SetIsOn(on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_markup_and_markup_extensions() {
        assert_eq!(esc(r#"a<b>&"c'{d}"#), "a&lt;b&gt;&amp;&quot;c&apos;{d}");
        assert_eq!(esc("{x}"), "{}{x}");
    }
}
