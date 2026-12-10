//! UI strings, typed by hand per locale. The keys are ours; the wording
//! follows the original app for en-US and tr-TR.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum S {
    ToastSnipTitle,
    ToastSnipBody,
    ToastSnipSavedBody,
    ToastVideoTitle,
    ToastVideoBody,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Tr,
}

pub fn lang() -> Lang {
    static L: OnceLock<Lang> = OnceLock::new();
    *L.get_or_init(|| {
        let mut buf = [0u16; 85];
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
        let name = String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1)]);
        if name.to_ascii_lowercase().starts_with("tr") {
            Lang::Tr
        } else {
            Lang::En
        }
    })
}

pub fn tr(s: S) -> &'static str {
    match lang() {
        Lang::En => en(s),
        Lang::Tr => tr_tr(s),
    }
}

fn en(s: S) -> &'static str {
    match s {
        S::ToastSnipTitle => "Snip copied to clipboard",
        S::ToastSnipBody => "Select here to mark up and share.",
        S::ToastSnipSavedBody => "Select here to mark up and share. Saved to Screenshots.",
        S::ToastVideoTitle => "Screen recording saved",
        S::ToastVideoBody => "Select here to view and share.",
    }
}

fn tr_tr(s: S) -> &'static str {
    match s {
        S::ToastSnipTitle => "Ekran alıntısı panoya kopyalandı",
        S::ToastSnipBody => "İşaretlemek ve paylaşmak için burayı seçin.",
        S::ToastSnipSavedBody => "İşaretlemek ve paylaşmak için burayı seçin. Ekran Görüntüleri klasörüne kaydedildi.",
        S::ToastVideoTitle => "Ekran kaydı kaydedildi",
        S::ToastVideoBody => "Görüntülemek ve paylaşmak için burayı seçin.",
    }
}
