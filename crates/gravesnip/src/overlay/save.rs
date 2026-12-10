//! "Save to" from the quick markup bar: a Save As dialog for the marked-up
//! snip. Runs on its own thread after the overlay has closed, so the
//! dialog never sits under the topmost overlay windows.

use crate::capture::Frame;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM,
    FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
};

/// Asks where to save, starting in `dir` with `name`, and saves `frame`
/// there in the format of the chosen extension. Returns the path saved.
/// Test hook: `GRAVESNIP_TEST_SAVE_TO=<path>` skips the dialog.
pub fn save_as(frame: &Frame, dir: &Path, name: &str) -> Option<PathBuf> {
    let path = match std::env::var_os("GRAVESNIP_TEST_SAVE_TO") {
        Some(p) => PathBuf::from(p),
        None => ask(dir, name)?,
    };
    crate::imaging::save(frame, &path).ok().map(|_| path)
}

fn ask(dir: &Path, name: &str) -> Option<PathBuf> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let specs = [
            COMDLG_FILTERSPEC {
                pszName: w!("PNG"),
                pszSpec: w!("*.png"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("JPG"),
                pszSpec: w!("*.jpg"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("GIF"),
                pszSpec: w!("*.gif"),
            },
        ];
        d.SetFileTypes(&specs).ok()?;
        d.SetFileTypeIndex(1).ok()?;
        d.SetDefaultExtension(w!("png")).ok()?;
        d.SetOptions(d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT)
            .ok()?;
        let _ = std::fs::create_dir_all(dir);
        if let Ok(item) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None)
        {
            let _ = d.SetFolder(&item);
        }
        let _ = d.SetFileName(&HSTRING::from(name));
        d.Show(None).ok()?;
        let item = d.GetResult().ok()?;
        let p: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}
