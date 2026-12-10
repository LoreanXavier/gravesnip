//! Editor commands that leave the canvas: clipboard, files, Paint, share,
//! print, text recognition, quick redact and QR codes.

use super::editor::{with, Win};
use super::editor_xaml as ex;
use super::markup::{find, load};
use crate::capture::Frame;
use crate::strings::{tr, S};
use gravesnip_core::edit::qr::Payload;
use gravesnip_core::edit::redact::{self, Category};
use gravesnip_core::edit::RectF;
use gravesnip_xaml as x;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows_core::Interface;

fn hwnd(h: isize) -> HWND {
    HWND(h as _)
}

pub(super) fn temp_dir() -> PathBuf {
    let d = crate::app::data_dir().join("temp");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Test scripts run on a hidden desktop of the same session, whose
/// clipboard is the user's: they never touch it.
pub(super) fn scripted() -> bool {
    std::env::var_os("GRAVESNIP_EDITOR_SCRIPT").is_some()
}

fn put_image(owner: HWND, f: Frame) -> bool {
    scripted() || crate::clipboard::put_image(owner, f)
}

fn put_text(owner: HWND, t: &str) -> bool {
    scripted() || crate::clipboard::put_text(owner, t)
}

/// Copies the edited image without telling the user (auto-copy).
pub fn copy_quiet(w: &mut Win) {
    if let Some(f) = w.export() {
        put_image(w.hwnd, f);
    }
}

pub fn copy(w: &mut Win) {
    let ok = w.export().is_some_and(|f| put_image(w.hwnd, f));
    w.toast(tr(if ok { S::EdCopied } else { S::EdCopyFailed }));
}

/// Save as dialog (PNG, JPG, GIF, BMP). Returns true if the image was
/// saved.
pub fn save_as(h: isize) -> bool {
    let Some(frame) = with(h, |w| w.export()).flatten() else {
        return false;
    };
    let dir = crate::app::screenshots_dir(&crate::app::settings());
    let Some(path) = save_dialog(hwnd(h), &dir) else {
        return false;
    };
    match crate::imaging::save(&frame, &path) {
        Ok(()) => {
            with(h, |w| {
                w.ed.history.mark_saved();
                w.path = Some(path.clone());
            });
            true
        }
        Err(_) => {
            with(h, |w| w.toast(tr(S::EdSaveFailed)));
            false
        }
    }
}

fn save_dialog(owner: HWND, dir: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
    };
    unsafe {
        let d: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let specs = [
            COMDLG_FILTERSPEC {
                pszName: w!("PNG"),
                pszSpec: w!("*.png"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("JPG"),
                pszSpec: w!("*.jpg;*.jpeg"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("GIF"),
                pszSpec: w!("*.gif"),
            },
            COMDLG_FILTERSPEC {
                pszName: w!("BMP"),
                pszSpec: w!("*.bmp"),
            },
        ];
        d.SetFileTypes(&specs).ok()?;
        d.SetFileTypeIndex(1).ok()?;
        d.SetDefaultExtension(w!("png")).ok()?;
        let opts = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT;
        d.SetOptions(opts).ok()?;
        let name = crate::app::timestamp_name("Screenshot", "png");
        let stem = name.trim_end_matches(".png");
        d.SetFileName(&HSTRING::from(stem)).ok()?;
        let _ = std::fs::create_dir_all(dir);
        if let Ok(item) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None)
        {
            let _ = d.SetFolder(&item);
        }
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        let mut path = PathBuf::from(s?);
        if path.extension().is_none() {
            let ext = match d.GetFileTypeIndex().unwrap_or(1) {
                2 => "jpg",
                3 => "gif",
                4 => "bmp",
                _ => "png",
            };
            path.set_extension(ext);
        }
        Some(path)
    }
}

/// Save dialog for one file type (the recording player's MP4 and GIF).
pub(super) fn save_one(
    owner: HWND,
    dir: &Path,
    filter: &str,
    ext: &str,
    name: &str,
) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
        FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
    };
    let (fname, fspec, fext) = (
        HSTRING::from(filter),
        HSTRING::from(format!("*.{ext}")),
        HSTRING::from(ext),
    );
    unsafe {
        let d: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let specs = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(fname.as_ptr()),
            pszSpec: PCWSTR(fspec.as_ptr()),
        }];
        d.SetFileTypes(&specs).ok()?;
        d.SetDefaultExtension(&fext).ok()?;
        let opts = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT;
        d.SetOptions(opts).ok()?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        let _ = std::fs::create_dir_all(dir);
        if let Ok(item) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir.as_os_str()), None)
        {
            let _ = d.SetFolder(&item);
        }
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        let mut path = PathBuf::from(s?);
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        Some(path)
    }
}

pub fn edit_in_paint(w: &mut Win) {
    let Some(f) = w.export() else { return };
    let p = temp_dir().join(crate::app::timestamp_name("Paint", "png"));
    let ok = crate::imaging::save(&f, &p).is_ok()
        && shell_exec(w.hwnd, "mspaint.exe", &format!("\"{}\"", p.display()));
    if !ok {
        w.toast(tr(S::EdPaintFailed));
    }
}

pub(super) fn shell_exec(owner: HWND, file: &str, args: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    // Paint is a packaged app: it opens on the visible desktop.
    if crate::headless::refuse(&format!("shell exec {file}")) {
        return false;
    }
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let r = unsafe {
        ShellExecuteW(
            Some(owner),
            w!("open"),
            &HSTRING::from(file),
            &HSTRING::from(args),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

pub fn open_folder(w: &mut Win) {
    let dir = crate::app::screenshots_dir(&crate::app::settings());
    let _ = std::fs::create_dir_all(&dir);
    if !shell_exec(w.hwnd, &dir.display().to_string(), "") {
        w.toast(tr(S::EdFolderFailed));
    }
}

/// Visual search hands the image to Bing in the browser: the image goes to
/// the clipboard and the visual search page opens, where it can be pasted.
/// Nothing is uploaded by this app.
pub fn visual_search(w: &mut Win) {
    copy_quiet(w);
    if !scripted() {
        shell_exec(w.hwnd, "https://www.bing.com/visualsearch", "");
    }
    w.toast(tr(S::EdCopied));
}

pub fn open_file(h: isize) {
    let Some(p) = crate::dialogs::pick_image(hwnd(h)) else {
        return;
    };
    match crate::imaging::load(&p) {
        Ok(f) => super::editor::load_into(hwnd(h), f, Some(p)),
        Err(_) => {
            with(h, |w| w.toast(tr(S::EdOpenFailed)));
        }
    }
}

/// Share through the Windows share sheet, as a PNG file and a bitmap.
pub fn share(h: isize) {
    let ok = (|| -> windows::core::Result<()> {
        use windows::ApplicationModel::DataTransfer::{
            DataRequestedEventArgs, DataTransferManager,
        };
        use windows::Foundation::TypedEventHandler;
        use windows::Storage::StorageFile;
        use windows::Storage::Streams::RandomAccessStreamReference;
        use windows::Win32::UI::Shell::IDataTransferManagerInterop;
        let frame = with(h, |w| w.export())
            .flatten()
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let p = temp_dir().join(crate::app::timestamp_name("Screenshot", "png"));
        crate::imaging::save(&frame, &p)?;
        let file_path = HSTRING::from(p.as_os_str());
        let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let dtm: DataTransferManager = unsafe { interop.GetForWindow(hwnd(h))? };
        if let Some(old) = with(h, |w| w.share_token.take()).flatten() {
            let _ = dtm.RemoveDataRequested(old);
        }
        let token = dtm.DataRequested(&TypedEventHandler::<
            DataTransferManager,
            DataRequestedEventArgs,
        >::new(move |_, args| {
            let Some(args) = args.as_ref() else {
                return Ok(());
            };
            let data = args.Request()?.Data()?;
            let props = data.Properties()?;
            props.SetTitle(&HSTRING::from(tr(S::AppName)))?;
            props.SetDescription(&HSTRING::from(tr(S::EdShareDesc)))?;
            let file = StorageFile::GetFileFromPathAsync(&file_path)?.join()?;
            data.SetBitmap(&RandomAccessStreamReference::CreateFromFile(&file)?)?;
            // The file as well, for targets that take files (mail, Teams).
            data.SetStorageItemsReadOnly(&StorageItems::of(file.cast()?)?)?;
            Ok(())
        }))?;
        with(h, |w| w.share_token = Some(token));
        unsafe { interop.ShowShareUIForWindow(hwnd(h)) }
    })();
    if let Err(e) = ok {
        crate::metrics::note("editor_share_failed", &format!("{e:?}"));
    }
}

type Item = windows::Storage::IStorageItem;
type Agile = windows_core::AgileReference<Item>;

/// A small `IIterable<IStorageItem>` for the share sheet. COM objects
/// must be `Send + Sync` and `IStorageItem` is neither, so the items are
/// held as agile references (storage items are agile objects).
#[windows_core::implement(windows_collections::IIterable<windows::Storage::IStorageItem>)]
pub(super) struct StorageItems(Vec<Agile>);

impl StorageItems {
    pub(super) fn of(item: Item) -> windows_core::Result<windows_collections::IIterable<Item>> {
        Ok(StorageItems(vec![windows_core::AgileReference::new(&item)?]).into())
    }
}

impl windows_collections::IIterable_Impl<windows::Storage::IStorageItem> for StorageItems_Impl {
    fn First(
        &self,
    ) -> windows_core::Result<windows_collections::IIterator<windows::Storage::IStorageItem>> {
        Ok(StorageIter {
            items: self.0.clone(),
            pos: std::sync::atomic::AtomicUsize::new(0),
        }
        .into())
    }
}

#[windows_core::implement(windows_collections::IIterator<windows::Storage::IStorageItem>)]
struct StorageIter {
    items: Vec<Agile>,
    pos: std::sync::atomic::AtomicUsize,
}

impl windows_collections::IIterator_Impl<windows::Storage::IStorageItem> for StorageIter_Impl {
    fn Current(&self) -> windows_core::Result<windows::Storage::IStorageItem> {
        let i = self.pos.load(std::sync::atomic::Ordering::Relaxed);
        match self.items.get(i) {
            Some(a) => a.resolve(),
            None => Err(windows::Win32::Foundation::E_BOUNDS.into()),
        }
    }
    fn HasCurrent(&self) -> windows_core::Result<bool> {
        Ok(self.pos.load(std::sync::atomic::Ordering::Relaxed) < self.items.len())
    }
    fn MoveNext(&self) -> windows_core::Result<bool> {
        let i = self.pos.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        Ok(i < self.items.len())
    }
    fn GetMany(
        &self,
        out: &mut [Option<windows::Storage::IStorageItem>],
    ) -> windows_core::Result<u32> {
        let start = self
            .pos
            .load(std::sync::atomic::Ordering::Relaxed)
            .min(self.items.len());
        let n = out.len().min(self.items.len() - start);
        for (o, it) in out.iter_mut().zip(&self.items[start..start + n]) {
            *o = Some(it.resolve()?);
        }
        self.pos.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        Ok(n as u32)
    }
}

/// Prints the image on one page, scaled to fit, with the print dialog.
pub fn print(h: isize) {
    let Some(frame) = with(h, |w| w.export()).flatten() else {
        return;
    };
    if let Err(e) = print_frame(hwnd(h), &frame) {
        if e.code() != windows::Win32::Foundation::E_ABORT {
            with(h, |w| w.toast(tr(S::EdPrintFailed)));
        }
    }
}

fn print_frame(owner: HWND, f: &Frame) -> windows::core::Result<()> {
    use windows::Win32::Foundation::{GlobalFree, E_ABORT, HGLOBAL};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
    use windows::Win32::UI::Controls::Dialogs::*;
    unsafe {
        let mut pd = PRINTDLGEXW {
            lStructSize: std::mem::size_of::<PRINTDLGEXW>() as u32,
            hwndOwner: owner,
            Flags: PD_RETURNDC
                | PD_NOPAGENUMS
                | PD_NOSELECTION
                | PD_NOCURRENTPAGE
                | PD_USEDEVMODECOPIESANDCOLLATE,
            nStartPage: START_PAGE_GENERAL,
            ..Default::default()
        };
        PrintDlgExW(&mut pd)?;
        let free = |pd: &PRINTDLGEXW| {
            if !pd.hDevMode.is_invalid() {
                let _ = GlobalFree(Some(pd.hDevMode));
            }
            if !pd.hDevNames.is_invalid() {
                let _ = GlobalFree(Some(pd.hDevNames));
            }
        };
        let _: Option<HGLOBAL> = None;
        if pd.dwResultAction != PD_RESULT_PRINT || pd.hDC.is_invalid() {
            free(&pd);
            return Err(E_ABORT.into());
        }
        let dc = pd.hDC;
        let (pw, ph) = (
            GetDeviceCaps(Some(dc), HORZRES),
            GetDeviceCaps(Some(dc), VERTRES),
        );
        let s = (pw as f32 / f.width as f32).min(ph as f32 / f.height as f32);
        let (dw, dh) = ((f.width as f32 * s) as i32, (f.height as f32 * s) as i32);
        let doc = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: w!("gravesnip"),
            ..Default::default()
        };
        let mut ok = StartDocW(dc, &doc) > 0 && StartPage(dc) > 0;
        if ok {
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: f.width as i32,
                    biHeight: -(f.height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            SetStretchBltMode(dc, HALFTONE);
            ok = StretchDIBits(
                dc,
                (pw - dw) / 2,
                (ph - dh) / 2,
                dw,
                dh,
                0,
                0,
                f.width as i32,
                f.height as i32,
                Some(f.bgra.as_ptr() as _),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            ) > 0;
            ok &= EndPage(dc) > 0;
            ok &= EndDoc(dc) > 0;
        }
        let _ = DeleteDC(dc);
        free(&pd);
        if ok {
            Ok(())
        } else {
            Err(windows::Win32::Foundation::E_FAIL.into())
        }
    }
}

/// Text recognition for the text actions, off the UI thread.
pub fn start_ocr(w: &mut Win) {
    let Some(f) = w.export() else { return };
    let crop = w.ed.doc.crop;
    let h = w.hwnd.0 as isize;
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
        }
        let too_small = f.width < 40 || f.height < 40;
        let too_large = f.width.max(f.height) > 30000;
        let res = if too_small || too_large {
            None
        } else {
            crate::ocr::recognize(&f).ok()
        };
        super::run(move || {
            with(h, |w| {
                let Some(t) = res else {
                    w.words = Some(Vec::new());
                    w.toast(tr(if too_small {
                        S::EdTooSmall
                    } else if too_large {
                        S::EdTooLarge
                    } else {
                        S::EdNoText
                    }));
                    return;
                };
                let words: Vec<(String, RectF)> = t
                    .lines
                    .iter()
                    .flat_map(|l| l.words.iter())
                    .map(|wd| {
                        (
                            wd.text.clone(),
                            RectF::new(
                                wd.rect.0 + crop.x,
                                wd.rect.1 + crop.y,
                                wd.rect.2,
                                wd.rect.3,
                            ),
                        )
                    })
                    .collect();
                if words.is_empty() {
                    w.toast(tr(S::EdNoText));
                }
                w.ocr_text = t.joined();
                w.words = Some(words);
                w.dirty = true;
            });
        });
    });
}

pub fn copy_all_text(w: &mut Win) {
    if w.ocr_text.is_empty() {
        w.toast(tr(S::EdNoText));
        return;
    }
    let ok = put_text(w.hwnd, &w.ocr_text);
    w.toast(tr(if ok { S::EdTextCopied } else { S::EdCopyFailed }));
}

fn redact_option(w: &Win, name: &str) -> bool {
    w.el::<x::ToggleMenuFlyoutItem>(name)
        .and_then(|t| t.IsChecked().ok())
        .unwrap_or(true)
}

pub fn quick_redact(w: &mut Win) {
    let Some(words) = w.words.clone() else { return };
    if words.is_empty() {
        w.toast(tr(S::EdNothingToRedact));
        return;
    }
    let texts: Vec<&str> = words.iter().map(|(t, _)| t.as_str()).collect();
    let mut counts = (0usize, 0usize);
    for (cat, on) in [
        (Category::Email, redact_option(w, "EdRedactEmails")),
        (Category::Phone, redact_option(w, "EdRedactPhones")),
    ] {
        if !on {
            continue;
        }
        let idx = redact::words_to_redact(&texts, cat);
        let rects: Vec<RectF> = idx.iter().map(|i| words[*i].1.inflate(2.0)).collect();
        let mut n = 0;
        let fx = w.ed.change(|d| {
            n = d.add_redactions(&rects, Some(cat));
            n > 0
        });
        w.apply(fx, None);
        let found = match cat {
            Category::Email => redact::find_emails(
                &words
                    .iter()
                    .map(|(t, _)| t.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .len(),
            Category::Phone => redact::find_phones(
                &words
                    .iter()
                    .map(|(t, _)| t.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
            .len(),
        };
        let found = if n > 0 { found.max(1) } else { 0 };
        if cat == Category::Email {
            counts.1 = found;
        } else {
            counts.0 = found;
        }
    }
    let msg = match counts {
        (0, 0) => tr(S::EdNothingToRedact).to_string(),
        (p, 0) => tr(S::EdPhonesRedacted).replace("{0}", &p.to_string()),
        (0, e) => tr(S::EdEmailsRedacted).replace("{0}", &e.to_string()),
        (p, e) => tr(S::EdBothRedacted)
            .replace("{0}", &p.to_string())
            .replace("{1}", &e.to_string()),
    };
    w.toast(&msg);
}

pub fn remove_redactions(w: &mut Win) {
    let fx = w.ed.change(|d| d.remove_redactions(None) > 0);
    if fx.doc {
        w.toast(tr(S::EdRedactionsRemoved));
    }
    w.apply(fx, None);
}

/// Looks for QR codes in the image, off the UI thread, and shows a button
/// for each one found.
pub fn start_qr(w: &mut Win) {
    let Some(f) = w.export() else { return };
    let h = w.hwnd.0 as isize;
    std::thread::spawn(move || {
        let found = detect_qr(&f);
        if found.is_empty() {
            return;
        }
        super::run(move || {
            with(h, |w| show_qr(w, found));
        });
    });
}

pub fn detect_qr(f: &Frame) -> Vec<String> {
    let luma = |x: usize, y: usize| {
        let i = y * f.stride as usize + x * 4;
        let (b, g, r) = (f.bgra[i] as u32, f.bgra[i + 1] as u32, f.bgra[i + 2] as u32);
        ((r * 299 + g * 587 + b * 114) / 1000) as u8
    };
    let mut img =
        rqrr::PreparedImage::prepare_from_greyscale(f.width as usize, f.height as usize, luma);
    let mut out = Vec::new();
    for g in img.detect_grids() {
        if let Ok((_, content)) = g.decode() {
            if !content.is_empty() && !out.contains(&content) {
                out.push(content);
            }
        }
    }
    out
}

fn show_qr(w: &mut Win, found: Vec<String>) {
    let Some(bar) = w.el::<x::Panel>("EdQrBar") else {
        return;
    };
    let Ok(children) = bar.Children() else { return };
    let _ = children.Clear();
    w.qr = found.clone();
    let h = w.hwnd.0 as isize;
    for (i, raw) in found.iter().enumerate() {
        let p = Payload::classify(raw);
        let (open, copy) = match p {
            Payload::Url(_) => (tr(S::EdOpenLink), tr(S::EdCopyLink)),
            Payload::Email(_) => (tr(S::EdSendEmail), tr(S::EdCopyEmail)),
            Payload::Phone(_) => (tr(S::EdCallPhone), tr(S::EdCopyPhone)),
            Payload::Text(_) => (tr(S::EdCopyText), tr(S::EdCopyText)),
        };
        let label = format!(
            "{open}: {}",
            gravesnip_core::edit::qr::preview(p.text(), 40)
        );
        let Ok(el) = load(&ex::qr_button(i, &label, copy)) else {
            continue;
        };
        let uri = p.open_uri();
        let text = p.text().to_string();
        if let Some(m) = find::<x::MenuFlyoutItem>(&el, &format!("EdQrOpen{i}")) {
            let (uri, text) = (uri.clone(), text.clone());
            let _ = m
                .Click(move |_, _| {
                    let (uri, text) = (uri.clone(), text.clone());
                    with(h, move |w| match &uri {
                        Some(u) => {
                            shell_exec(w.hwnd, u, "");
                        }
                        None => {
                            put_text(w.hwnd, &text);
                            w.toast(tr(S::EdCopied));
                        }
                    });
                })
                .map(|r| r.forget());
        }
        if let Some(m) = find::<x::MenuFlyoutItem>(&el, &format!("EdQrCopy{i}")) {
            let _ = m
                .Click(move |_, _| {
                    let text = text.clone();
                    with(h, move |w| {
                        put_text(w.hwnd, &text);
                        w.toast(tr(S::EdCopied));
                    });
                })
                .map(|r| r.forget());
        }
        if let Ok(e) = el.cast::<x::UIElement>() {
            let _ = children.Append(&e);
        }
    }
    w.vis("EdQrBar", true);
}

/// Script commands (GRAVESNIP_EDITOR_SCRIPT), named like the UI actions.
pub fn command(h: isize, c: &str) {
    let (name, arg) = c.split_once(' ').unwrap_or((c, ""));
    match name {
        "save" if !arg.is_empty() => {
            if let Some(f) = with(h, |w| w.export()).flatten() {
                if crate::imaging::save(&f, Path::new(arg)).is_ok() {
                    with(h, |w| w.ed.history.mark_saved());
                }
            }
        }
        "print" => print(h),
        "share" => share(h),
        "settings" => super::home::settings_from(hwnd(h)),
        "flyout" => {
            // Test hook: open a button's flyout (layout checks).
            with(h, |w| {
                let Some(el) = w.el::<x::FrameworkElement>(arg) else {
                    return;
                };
                let fly = el
                    .cast::<x::IButtonWithFlyout>()
                    .ok()
                    .and_then(|b| b.Flyout().ok());
                match fly {
                    Some(f) => {
                        let _ = f.ShowAt(&el);
                    }
                    None => {
                        let _ = x::FlyoutBase::ShowAttachedFlyout(&el);
                    }
                }
            });
        }
        "theme" => {
            // Test hook: force the page theme (light/dark checks).
            if let Some(root) = super::home::page(hwnd(h)) {
                super::set_theme(&root, arg == "dark");
            }
        }
        "window" => {
            // Test hook: resize the window (breakpoint checks).
            let mut it = arg.split(' ').filter_map(|v| v.parse::<i32>().ok());
            if let (Some(cx), Some(cy)) = (it.next(), it.next()) {
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetWindowPos, SWP_NOMOVE, SWP_NOZORDER,
                };
                unsafe {
                    let _ = SetWindowPos(hwnd(h), None, 0, 0, cx, cy, SWP_NOMOVE | SWP_NOZORDER);
                }
            }
        }
        _ => {
            with(h, |w| {
                let fx = match name {
                    "undo" => w.ed.undo(),
                    "redo" => w.ed.redo(),
                    "erase-all" => w.ed.erase_all(),
                    "zoom-in" => {
                        let z = w.ed.view.step_in();
                        w.ed.zoom_to(z)
                    }
                    "zoom-out" => {
                        let z = w.ed.view.step_out();
                        w.ed.zoom_to(z)
                    }
                    "zoom-100" => w.ed.zoom_to(1.0),
                    "zoom-fit" => w.ed.zoom_fit(),
                    "ruler" => w.ed.toggle_ruler(false),
                    "protractor" => w.ed.toggle_ruler(true),
                    "emoji" => {
                        w.ed.insert_emoji(if arg.is_empty() { "\u{1F44D}" } else { arg })
                    }
                    "rotate" => w.ed.rotate_selection(arg.parse().unwrap_or(90.0)),
                    "delete" => w.ed.delete_selection(),
                    "apply-crop" => w.ed.apply_crop(),
                    "finish-text" => w.ed.finish_text(),
                    _ => {
                        match name {
                            "copy" => copy(w),
                            "redact" => quick_redact(w),
                            "remove-redactions" => remove_redactions(w),
                            "copy-text" => copy_all_text(w),
                            "paint" => edit_in_paint(w),
                            "toast" => w.toast(arg),
                            _ => {}
                        }
                        Default::default()
                    }
                };
                w.apply(fx, None);
                w.sync_tools();
                w.dirty = true;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_items_iterate() {
        use windows::Storage::StorageFile;
        let p = std::env::temp_dir().join("gravesnip-share-test.txt");
        std::fs::write(&p, b"x").unwrap();
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_os_str()))
            .unwrap()
            .join()
            .unwrap();
        let items = StorageItems::of(file.cast().unwrap()).unwrap();
        let it = items.First().unwrap();
        assert!(it.HasCurrent().unwrap());
        let name = it.Current().unwrap().Name().unwrap();
        assert_eq!(name, HSTRING::from("gravesnip-share-test.txt"));
        assert!(!it.MoveNext().unwrap());
        assert!(!it.HasCurrent().unwrap());
        let mut out = [None, None];
        assert_eq!(items.First().unwrap().GetMany(&mut out).unwrap(), 1);
        assert!(out[0].is_some() && out[1].is_none());
        let _ = std::fs::remove_file(p);
    }
}
