//! Common Windows dialogs: folder picker, image file picker, colour picker.

use std::path::PathBuf;
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Controls::Dialogs::{
    ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

fn open_dialog(owner: HWND, folders: bool) -> Option<PathBuf> {
    unsafe {
        let d: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut opts = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        if folders {
            opts |= FOS_PICKFOLDERS;
        } else {
            let specs = [
                COMDLG_FILTERSPEC { pszName: w!("Images"), pszSpec: w!("*.png;*.jpg;*.jpeg;*.jpe;*.jfif;*.gif;*.bmp;*.dib;*.tif;*.tiff;*.ico;*.heic;*.webp") },
                COMDLG_FILTERSPEC { pszName: w!("*.*"), pszSpec: w!("*.*") },
            ];
            d.SetFileTypes(&specs).ok()?;
        }
        d.SetOptions(opts).ok()?;
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

pub fn pick_folder(owner: HWND) -> Option<PathBuf> {
    open_dialog(owner, true)
}

pub fn pick_image(owner: HWND) -> Option<PathBuf> {
    open_dialog(owner, false)
}

pub fn pick_color(owner: HWND, cur: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    static mut CUSTOM: [COLORREF; 16] = [COLORREF(0xFFFFFF); 16];
    unsafe {
        let mut cc = CHOOSECOLORW {
            lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: owner,
            rgbResult: COLORREF(cur.0 as u32 | (cur.1 as u32) << 8 | (cur.2 as u32) << 16),
            lpCustColors: &raw mut CUSTOM as *mut COLORREF,
            Flags: CC_ANYCOLOR | CC_FULLOPEN | CC_RGBINIT,
            ..Default::default()
        };
        if ChooseColorW(&mut cc).as_bool() {
            let v = cc.rgbResult.0;
            Some((v as u8, (v >> 8) as u8, (v >> 16) as u8))
        } else {
            None
        }
    }
}
