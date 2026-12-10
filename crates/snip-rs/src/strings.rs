//! UI strings, typed by hand per locale. The keys are ours. en-US wording
//! follows the original app; tr-TR is our own translation in Microsoft's
//! Turkish terminology, because the original ships no tr-TR strings on the
//! reference machine (see docs/decisions.md).

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Tr,
}

pub fn lang() -> Lang {
    static L: OnceLock<Lang> = OnceLock::new();
    *L.get_or_init(|| {
        if let Ok(v) = std::env::var("SNIP_RS_LANG") {
            return if v.starts_with("tr") { Lang::Tr } else { Lang::En };
        }
        let n = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        // PRIMARYLANGID 0x1F is Turkish
        if n & 0x3FF == 0x1F {
            Lang::Tr
        } else {
            Lang::En
        }
    })
}

macro_rules! strings {
    ($($k:ident => $en:expr, $tr:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[allow(dead_code)]
        pub enum S { $($k),* }
        pub fn tr(s: S) -> &'static str {
            match (lang(), s) {
                $((Lang::En, S::$k) => $en, (Lang::Tr, S::$k) => $tr,)*
            }
        }
    };
}

strings! {
    AppName => "snip-rs", "snip-rs";
    On => "On", "Açık";
    Off => "Off", "Kapalı";
    Back => "Back", "Geri";

    // Toasts
    ToastSnipTitle => "Screenshot copied to clipboard", "Ekran görüntüsü panoya kopyalandı";
    ToastSnipBody => "Select here to mark up and share.", "İşaretlemek ve paylaşmak için burayı seçin.";
    ToastSnipSavedBody => "Automatically saved to screenshots folder.", "Ekran görüntüleri klasörüne otomatik olarak kaydedildi.";
    ToastSaveFailedTitle => "Screenshot wasn't automatically saved", "Ekran görüntüsü otomatik olarak kaydedilmedi";
    ToastSaveFailedBody => "Your screenshot was still copied to the clipboard.", "Ekran görüntünüz yine de panoya kopyalandı.";
    ToastVideoTitle => "Screen recording saved", "Ekran kaydı kaydedildi";
    ToastVideoBody => "Select here to view and share.", "Görüntülemek ve paylaşmak için burayı seçin.";

    // Settings page
    Settings => "Settings", "Ayarlar";
    SecSnipping => "Snipping", "Ekran alıntısı alma";
    AutoCopy => "Automatically copy changes", "Değişiklikleri otomatik olarak kopyala";
    AutoCopyShotSub => "Edits to your screenshot are automatically copied to your clipboard", "Ekran görüntünüzde yaptığınız düzenlemeler otomatik olarak panonuza kopyalanır";
    AutoSaveShots => "Automatically save original screenshots", "Orijinal ekran görüntülerini otomatik olarak kaydet";
    ShotsSavedTo => "Screenshots are saved to", "Ekran görüntülerinin kaydedildiği yer";
    Change => "Change", "Değiştir";
    OpenFolder => "Open folder", "Klasörü aç";
    AskSaveShots => "Ask to save edited screenshots", "Düzenlenen ekran görüntülerini kaydetmeyi sor";
    MultiWindows => "Multiple windows", "Birden çok pencere";
    MultiWindowsSub => "Open new screenshots in different windows", "Yeni ekran görüntülerini farklı pencerelerde aç";
    AddBorder => "Add border to each screenshot", "Her ekran görüntüsüne kenarlık ekle";
    BorderColor => "Color", "Renk";
    BorderThickness => "Thickness", "Kalınlık";
    Hdr => "HDR screenshot color corrector", "HDR ekran görüntüsü renk düzelticisi";
    HdrSub => "Adjusts colors for screenshots taken on HDR monitors", "HDR monitörlerde alınan ekran görüntülerinin renklerini ayarlar";
    SecRecording => "Screen recording", "Ekran kaydı";
    AutoCopyRecSub => "Edits to your screen recording are automatically copied to your clipboard", "Ekran kaydınızda yaptığınız düzenlemeler otomatik olarak panonuza kopyalanır";
    AutoSaveRecs => "Automatically save original screen recordings", "Orijinal ekran kayıtlarını otomatik olarak kaydet";
    RecsSavedTo => "Screen recordings are saved to", "Ekran kayıtlarının kaydedildiği yer";
    AskSaveRecs => "Ask to save edited screen recordings", "Düzenlenen ekran kayıtlarını kaydetmeyi sor";
    MicDefault => "Include microphone input by default when a screen recording starts", "Ekran kaydı başladığında mikrofon girişini varsayılan olarak dahil et";
    SysAudioDefault => "Include system audio by default when a screen recording starts", "Ekran kaydı başladığında sistem sesini varsayılan olarak dahil et";
    SecShortcuts => "Shortcuts", "Kısayollar";
    PrintScreen => "Use the Print screen key to open snip-rs", "snip-rs'i açmak için Print Screen tuşunu kullan";
    ChangeInWindows => "Change in Windows settings", "Windows ayarlarında değiştir";
    SecAppearance => "Appearance", "Görünüm";
    AppTheme => "App theme", "Uygulama teması";
    Light => "Light", "Açık";
    Dark => "Dark", "Koyu";
    UseSystem => "Use system setting", "Sistem ayarını kullan";
    AboutApp => "About this app", "Bu uygulama hakkında";
    SendFeedback => "Send feedback", "Geri bildirim gönder";
    License => "License", "Lisans";
    SourceCode => "Source code", "Kaynak kodu";
    Unaffiliated => "Not affiliated with Microsoft.", "Microsoft ile bağlantılı değildir.";

    // Our additions: recording quality
    RecQuality => "Recording quality", "Kayıt kalitesi";
    RecQualitySub => "Resolution, frame rate and format of new screen recordings", "Yeni ekran kayıtlarının çözünürlüğü, kare hızı ve biçimi";
    Resolution => "Resolution", "Çözünürlük";
    ResNative => "Same as screen", "Ekranla aynı";
    FrameRate => "Frame rate", "Kare hızı";
    Fps => "fps", "fps";
    VideoFormat => "Video format", "Video biçimi";
    Quality => "Quality", "Kalite";
    QStandard => "Standard", "Standart";
    QHigh => "High", "Yüksek";
    QMaximum => "Maximum", "En yüksek";
    QCustom => "Custom bitrate", "Özel bit hızı";
    Bitrate => "Video bitrate (kbps)", "Video bit hızı (kbps)";
    AudioQuality => "Audio bitrate", "Ses bit hızı";
    ShowCursor => "Show mouse pointer in recordings", "Kayıtlarda fare işaretçisini göster";

    // Our additions: app behaviour
    SecStartup => "Startup and updates", "Başlangıç ve güncellemeler";
    StartAtLogin => "Start when I sign in", "Oturum açtığımda başlat";
    StartAtLoginSub => "Keeps the shortcut fast by having snip-rs ready in the background", "snip-rs arka planda hazır beklediği için kısayol hızlı açılır";
    CheckUpdates => "Check for updates", "Güncellemeleri denetle";
    CheckUpdatesSub => "Once a day, asks GitHub for a newer release. Nothing else is sent.", "Günde bir kez GitHub'dan yeni sürüm olup olmadığını sorar. Başka hiçbir şey gönderilmez.";
    DefaultHandler => "Open snip-rs with Windows + Shift + S", "Windows + Shift + S ile snip-rs'i aç";
    DefaultHandlerYes => "snip-rs is the screen snipping app", "Ekran alıntısı uygulaması snip-rs";
    DefaultHandlerNo => "Another app handles screen snipping", "Ekran alıntısını başka bir uygulama açıyor";
    SetDefault => "Set as default", "Varsayılan yap";

    // Home page
    New => "New", "Yeni";
    PressToSnip => "to start a snip", "tuşlarına basarak ekran alıntısı alın";
    PressToRecord => "to start a recording", "tuşlarına basarak kayıt başlatın";
    Press => "Press", "";
    MoreOptions => "See more", "Daha fazlasını görüntüle";
    NewTip => "New screenshot (Ctrl + N)", "Yeni ekran görüntüsü (Ctrl + N)";
    NewRecordTip => "New recording (Ctrl + N)", "Yeni kayıt (Ctrl + N)";
    SnipMode => "Snip", "Alıntı";
    RecordMode => "Record", "Kaydet";
    SnippingMode => "Snipping mode", "Ekran alıntısı modu";
    ModeRectangle => "Rectangle", "Dikdörtgen";
    ModeWindow => "Window", "Pencere";
    ModeFullscreen => "Full screen", "Tam ekran";
    ModeFreeform => "Freeform", "Serbest biçim";
    Delay => "Delay", "Gecikme";
    NoDelay => "No delay", "Gecikme yok";
    DelaySeconds => "{0}-second delay", "{0} saniye gecikme";
    TextExtractor => "Text extractor", "Metin ayıklayıcı";
    OpenFile => "Open file", "Dosya aç";

    // First run (ours)
    FirstRunTitle => "Open snip-rs with Windows + Shift + S", "Windows + Shift + S ile snip-rs'i açın";
    FirstRunBody => "Windows decides which app opens when you press Windows + Shift + S or Print Screen. Only you can change that choice; snip-rs can't change it for you.", "Windows + Shift + S veya Print Screen tuşuna bastığınızda hangi uygulamanın açılacağına Windows karar verir. Bu seçimi yalnızca siz değiştirebilirsiniz; snip-rs bunu sizin yerinize yapamaz.";
    FirstRunSteps => "On the next page, select MS-SCREENCLIP and choose snip-rs. You can switch back to Snipping Tool the same way at any time.", "Sonraki sayfada MS-SCREENCLIP öğesini seçin ve snip-rs'i seçin. Aynı yoldan istediğiniz zaman Ekran Alıntısı Aracı'na geri dönebilirsiniz.";
    FirstRunOpen => "Open Settings", "Ayarları aç";
    FirstRunLater => "Not now", "Şimdi değil";

    // --- editor (strings for the editor window go below this line) ---

    // --- overlay (strings for capture overlay modes go below this line) ---
    OvSnipArea => "Snipping area", "Ekran alıntısı alanı";
    OvRecordArea => "Recording area", "Kayıt alanı";
    OvQuickMarkupTip => "Quick markup (Ctrl + E)", "Hızlı işaretleme (Ctrl + E)";
    OvColorPicker => "Color picker", "Renk seçici";
    OvTextExtractor => "Text extractor", "Metin ayıklayıcı";
    OvCloseTip => "Close (Esc)", "Kapat (Esc)";
    OvBackTip => "Back to main screen capture controls", "Ana ekran yakalama denetimlerine dön";
    OvFormatTip => "Default color format", "Varsayılan renk biçimi";
    OvCopyAllText => "Copy all text", "Tüm metni kopyala";
    OvCopyAllTextTip => "Copy all text in the selected area", "Seçili alandaki tüm metni kopyala";
    OvCopySelectedText => "Copy selected text", "Seçili metni kopyala";
    OvColorFormat => "Color format", "Renk biçimi";
    OvMoreOptions => "More options", "Diğer seçenekler";
    OvCancelTip => "Cancel (Esc)", "İptal (Esc)";
    OvAutoCopyText => "Automatically copy text", "Metni otomatik olarak kopyala";
    OvRemoveLineBreaks => "Remove line breaks", "Satır sonlarını kaldır";
    OvCapture => "Capture", "Yakala";
    OvSaveTo => "Save to", "Şuraya kaydet";
    OvCopyOnly => "Copy only", "Yalnızca kopyala";
    OvShare => "Share", "Paylaş";
    OvText => "Add text", "Metin ekle";
    OvTextPlaceholder => "Add text", "Metin ekle";
    OvFont => "Font", "Yazı tipi";
    OvFontSize => "Font size", "Yazı tipi boyutu";
    OvBold => "Bold (Ctrl + B)", "Kalın (Ctrl + B)";
    OvItalic => "Italic (Ctrl + I)", "İtalik (Ctrl + I)";
    OvUnderline => "Underline (Ctrl + U)", "Altı çizili (Ctrl + U)";
    OvAlign => "Align text", "Metni hizala";
    OvAlignLeft => "Left", "Sol";
    OvAlignCenter => "Center", "Orta";
    OvAlignRight => "Right", "Sağ";
    OvTextColor => "Text color", "Metin rengi";
    OvTextHighlight => "Text highlight color", "Metin vurgu rengi";
    OvPen => "Ballpoint pen", "Tükenmez kalem";
    OvHighlighter => "Highlighter", "Vurgulayıcı";
    OvEraser => "Eraser", "Silgi";
    OvShapes => "Shapes", "Şekiller";
    OvSquare => "Square", "Kare";
    OvOval => "Oval", "Oval";
    OvLine => "Straight line", "Düz çizgi";
    OvArrow => "Arrow", "Ok";
    OvUndoTip => "Undo (Ctrl + Z)", "Geri al (Ctrl + Z)";
    OvRedoTip => "Redo (Ctrl + Y)", "Yinele (Ctrl + Y)";
    OvDiscardTip => "Discard screenshot (Esc)", "Ekran görüntüsünü at (Esc)";
    OvColorCopied => "Color copied", "Renk kopyalandı";
    OvColorCopyFailed => "Couldn't copy that color.", "Bu renk kopyalanamadı.";
    OvTextCopied => "Text copied", "Metin kopyalandı";
    OvTextCopyFailed => "Couldn't copy that text.", "Bu metin kopyalanamadı.";
    OvNoText => "There was no text detected", "Hiç metin algılanmadı";
    OvTooSmall => "This region is too small to scan for text", "Bu bölge metin taramak için çok küçük";
    OvDrawRegion => "Draw a region to copy text", "Metin kopyalamak için bir bölge çizin";
    OvShotCopied => "Screenshot copied", "Ekran görüntüsü kopyalandı";
    OvShotSaved => "Screenshot saved", "Ekran görüntüsü kaydedildi";
    OvCopy => "Copy", "Kopyala";
    OvSelectAll => "Select all", "Tümünü seç";
    OvTipTitle => "Annotate live on your screen", "Ekranınızda canlı açıklama ekleyin";
    OvTipSubtitle => "Quick markup lets you draw on your screen in real time.", "Hızlı işaretleme, ekranınızda gerçek zamanlı çizim yapmanızı sağlar.";
    OvGotIt => "Got it", "Anladım";
    OvNoWindows => "There are no windows to select", "Seçilecek pencere yok";

    // --- packaging (installer, updates) ---
}
