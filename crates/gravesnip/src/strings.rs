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
        if let Ok(v) = std::env::var("GRAVESNIP_LANG") {
            return if v.starts_with("tr") {
                Lang::Tr
            } else {
                Lang::En
            };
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
    AppName => "gravesnip", "gravesnip";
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
    PrintScreen => "Use the Print screen key to open gravesnip", "gravesnip'i açmak için Print Screen tuşunu kullan";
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
    StartAtLoginSub => "Keeps the shortcut fast by having gravesnip ready in the background", "gravesnip arka planda hazır beklediği için kısayol hızlı açılır";
    CheckUpdates => "Check for updates", "Güncellemeleri denetle";
    CheckUpdatesSub => "Once a day, asks GitHub for a newer release. Nothing else is sent.", "Günde bir kez GitHub'dan yeni sürüm olup olmadığını sorar. Başka hiçbir şey gönderilmez.";
    DefaultHandler => "Open gravesnip with Windows + Shift + S", "Windows + Shift + S ile gravesnip'i aç";
    DefaultHandlerYes => "gravesnip is the screen snipping app", "Ekran alıntısı uygulaması gravesnip";
    DefaultHandlerNo => "Another app handles screen snipping", "Ekran alıntısını başka bir uygulama açıyor";
    DefaultHandlerNotYet => "Not set yet. Try again, or pick gravesnip in Settings > Apps > Default apps.", "Henüz ayarlanmadı. Yeniden deneyin ya da gravesnip'i Ayarlar > Uygulamalar > Varsayılan uygulamalar'da seçin.";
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

    // Win+Shift+S default: setup finish, first run, lost default (ours)
    HandlerInstalled => "gravesnip is installed", "gravesnip yüklendi";
    HandlerUpdated => "gravesnip is updated", "gravesnip güncellendi";
    HandlerFirstRun => "Open gravesnip with Windows + Shift + S", "Windows + Shift + S ile gravesnip'i açın";
    HandlerLostTitle => "Windows + Shift + S no longer opens gravesnip", "Windows + Shift + S artık gravesnip'i açmıyor";
    HandlerAskBody => "Windows asks you once which app opens Windows + Shift + S and Print Screen.", "Windows + Shift + S ve Print Screen tuşlarının hangi uygulamayı açacağını Windows size bir kez sorar.";
    HandlerLostBody => "A Windows update or another app changed it.", "Bir Windows güncellemesi ya da başka bir uygulama bunu değiştirdi.";
    HandlerAskSteps => "In the window that opens, select gravesnip, then Set default. You can switch back to Snipping Tool the same way.", "Açılan pencerede gravesnip'i, ardından Varsayılan olarak ayarla'yı seçin. Aynı yoldan Ekran Alıntısı Aracı'na geri dönebilirsiniz.";
    HandlerMakeDefault => "Make Win+Shift+S open gravesnip", "Win+Shift+S gravesnip'i açsın";
    HandlerNotNow => "Not now", "Şimdi değil";
    HandlerNeverAsk => "Don't ask again", "Bir daha sorma";
    HandlerWorking => "Waiting for Windows. Select gravesnip, then Set default.", "Windows bekleniyor. gravesnip'i, ardından Varsayılan olarak ayarla'yı seçin.";
    HandlerDoneTitle => "Windows + Shift + S opens gravesnip", "Windows + Shift + S gravesnip'i açıyor";
    HandlerDoneBody => "Press Windows + Shift + S to try it.", "Denemek için Windows + Shift + S tuşlarına basın.";
    HandlerNotYetTitle => "Not set yet", "Henüz ayarlanmadı";
    HandlerNotYetBody => "Windows + Shift + S still opens another app. Try again, or pick gravesnip in Settings.", "Windows + Shift + S hâlâ başka bir uygulamayı açıyor. Yeniden deneyin ya da gravesnip'i Ayarlar'da seçin.";
    HandlerFallbackBody => "Settings is open. Select MS-SCREENCLIP, select gravesnip, then Set default.", "Ayarlar açık. MS-SCREENCLIP'i, gravesnip'i ve ardından Varsayılan olarak ayarla'yı seçin.";
    HandlerTryAgain => "Try again", "Yeniden dene";
    HandlerOpenSettings => "Open Settings", "Ayarları aç";
    HandlerCheckAgain => "Check again", "Yeniden denetle";
    HandlerClose => "Close", "Kapat";
    HandlerToastTitle => "Windows + Shift + S no longer opens gravesnip", "Windows + Shift + S artık gravesnip'i açmıyor";
    HandlerToastBody => "Select Fix to set it back in one step.", "Tek adımda geri almak için Düzelt'i seçin.";
    HandlerToastFix => "Fix", "Düzelt";

    // --- editor (strings for the editor window go below this line) ---
    // Editor toolbar
    EdPen => "Ballpoint pen", "Tükenmez kalem";
    EdHighlighter => "Highlighter", "Vurgulayıcı";
    EdEraser => "Eraser", "Silgi";
    EdStrokeEraser => "Stroke eraser", "Darbe silgisi";
    EdEraseAll => "Erase all mark-ups", "Tüm işaretlemeleri sil";
    EdErasedAll => "All mark-ups have been successfully erased.", "Tüm işaretlemeler başarıyla silindi.";
    EdShapes => "Shapes", "Şekiller";
    EdAddText => "Add text", "Metin ekle";
    EdCrop => "Image crop", "Görüntü kırpma";
    EdScanText => "Scan text", "Metni tara";
    EdUndo => "Undo (Ctrl + Z)", "Geri al (Ctrl + Z)";
    EdUndoName => "Undo", "Geri al";
    EdRedo => "Redo (Ctrl + Y)", "Yinele (Ctrl + Y)";
    EdRedoName => "Redo", "Yinele";
    EdEditInPaint => "Edit in Paint", "Paint'te düzenle";
    EdSaveTip => "Save as (Ctrl + S)", "Farklı kaydet (Ctrl + S)";
    EdSaveAs => "Save as", "Farklı kaydet";
    EdCopyTip => "Copy (Ctrl + C)", "Kopyala (Ctrl + C)";
    EdCopy => "Copy", "Kopyala";
    EdShare => "Share", "Paylaş";
    EdZoom => "Zoom", "Yakınlaştırma";
    EdZoom100 => "100%", "%100";
    EdZoomIn => "Zoom in", "Yakınlaştır";
    EdZoomOut => "Zoom out", "Uzaklaştır";
    EdFit => "Fit to window", "Pencereye sığdır";
    EdShowRuler => "Show ruler", "Cetveli göster";
    EdHideRuler => "Hide ruler", "Cetveli gizle";
    EdProtractor => "Protractor", "İletki";
    EdVisualSearch => "Visual Search with Bing", "Bing ile Görsel Arama";
    EdOpenShotsFolder => "Open screenshots folder", "Ekran görüntüleri klasörünü aç";
    EdPrint => "Print", "Yazdır";
    EdColor => "Color", "Renk";
    EdSize => "Size", "Boyut";
    EdThickness => "Thickness", "Kalınlık";
    EdTransparent => "Transparent", "Saydam";
    EdOpacity => "Opacity", "Opaklık";
    // Shapes and text toolbars
    EdEmoji => "Emoji", "Emoji";
    EdSquare => "Square", "Kare";
    EdOval => "Oval", "Oval";
    EdLine => "Straight line", "Düz çizgi";
    EdArrow => "Arrow", "Ok";
    EdFill => "Fill", "Dolgu";
    EdOutline => "Outline", "Ana hat";
    EdFont => "Font", "Yazı tipi";
    EdFontSize => "Font size", "Yazı tipi boyutu";
    EdBold => "Bold (Ctrl + B)", "Kalın (Ctrl + B)";
    EdItalic => "Italic (Ctrl + I)", "İtalik (Ctrl + I)";
    EdUnderline => "Underline (Ctrl + U)", "Altı çizili (Ctrl + U)";
    EdAlign => "Align text", "Metni hizala";
    EdAlignLeft => "Left", "Sol";
    EdAlignCenter => "Center", "Orta";
    EdAlignRight => "Right", "Sağ";
    EdTextColor => "Text color", "Metin rengi";
    EdTextHighlight => "Text highlight color", "Metin vurgu rengi";
    EdDelete => "Delete", "Sil";
    EdRotateRight => "Rotate right 90°", "Sağa 90° döndür";
    EdRotateLeft => "Rotate left 90°", "Sola 90° döndür";
    EdRotate180 => "Rotate 180°", "180° döndür";
    // Crop
    EdApplyTip => "Apply (Enter)", "Uygula (Enter)";
    EdApply => "Apply", "Uygula";
    EdCancelTip => "Cancel (Esc)", "İptal (Esc)";
    EdCancel => "Cancel", "İptal";
    EdMinCrop => "Minimum crop size reached", "En küçük kırpma boyutuna ulaşıldı";
    // Text actions
    EdCopyAllText => "Copy all text", "Tüm metni kopyala";
    EdQuickRedact => "Quick redact", "Hızlı karartma";
    EdQuickRedactOptions => "Quick redact options", "Hızlı karartma seçenekleri";
    EdEmails => "Email addresses", "E-posta adresleri";
    EdPhones => "Phone numbers", "Telefon numaraları";
    EdRemoveRedactions => "Remove all redactions", "Tüm karartmaları kaldır";
    EdEmailsRedacted => "{0} emails redacted.", "{0} e-posta karartıldı.";
    EdPhonesRedacted => "{0} phone numbers redacted.", "{0} telefon numarası karartıldı.";
    EdBothRedacted => "{0} phone numbers and {1} emails redacted.", "{0} telefon numarası ve {1} e-posta karartıldı.";
    EdRedactionsRemoved => "All redactions removed from image.", "Tüm karartmalar görüntüden kaldırıldı.";
    EdNothingToRedact => "There was no text to quick redact", "Hızlı karartılacak metin yoktu";
    EdNoText => "There was no text detected.", "Hiç metin algılanmadı.";
    EdTooLarge => "This image is too large to scan for text.", "Bu görüntü metin taraması için çok büyük.";
    EdTooSmall => "This image is too small to scan for text.", "Bu görüntü metin taraması için çok küçük.";
    EdRedactWarning => "Make sure all sensitive info has been redacted.", "Tüm hassas bilgilerin karartıldığından emin olun.";
    EdTextCopied => "Text copied", "Metin kopyalandı";
    EdCopied => "Copied to clipboard", "Panoya kopyalandı";
    EdFileSaved => "File saved", "Dosya kaydedildi";
    // QR codes
    EdOpenLink => "Open link", "Bağlantıyı aç";
    EdCopyLink => "Copy link", "Bağlantıyı kopyala";
    EdSendEmail => "Send email", "E-posta gönder";
    EdCopyEmail => "Copy email", "E-postayı kopyala";
    EdCallPhone => "Call phone number", "Telefon numarasını ara";
    EdCopyPhone => "Copy phone number", "Telefon numarasını kopyala";
    EdCopyText => "Copy text", "Metni kopyala";
    EdQrDetected => "QR codes detected. {0}", "QR kodları algılandı. {0}";
    EdNoQr => "No QR codes detected", "QR kodu algılanmadı";
    // Unsaved changes
    EdSaveTitle => "Do you want to save your work?", "Çalışmanızı kaydetmek istiyor musunuz?";
    EdSaveSubtitle => "There are unsaved changes.", "Kaydedilmemiş değişiklikler var.";
    EdSave => "Save", "Kaydet";
    EdDontSave => "Don’t save", "Kaydetme";
    // Errors
    EdCopyFailed => "Couldn't copy that image.", "Bu görüntü kopyalanamadı.";
    EdSaveFailed => "Couldn’t save that image.", "Bu görüntü kaydedilemedi.";
    EdPrintFailed => "Failed to print.", "Yazdırılamadı.";
    EdOpenFailed => "Couldn't open this file", "Bu dosya açılamadı";
    EdPaintFailed => "Couldn't open image in Paint", "Görüntü Paint'te açılamadı";
    EdFolderFailed => "Couldn't open screenshots folder", "Ekran görüntüleri klasörü açılamadı";
    EdShareDesc => "Share this snip", "Bu ekran alıntısını paylaş";
    // Colour names (palette tooltips)
    ColBlack => "Black", "Siyah";
    ColWhite => "White", "Beyaz";
    ColSilver => "Silver", "Gümüş";
    ColGray => "Gray", "Gri";
    ColDarkGray => "Dark gray", "Koyu gri";
    ColIronGray => "Iron gray", "Demir grisi";
    ColRed => "Red", "Kırmızı";
    ColRedOrange => "Red-orange", "Kırmızı-turuncu";
    ColOrange => "Orange", "Turuncu";
    ColGold => "Gold", "Altın";
    ColYellow => "Yellow", "Sarı";
    ColGrassGreen => "Grass green", "Çimen yeşili";
    ColGreen => "Green", "Yeşil";
    ColDarkGreen => "Dark green", "Koyu yeşil";
    ColTeal => "Teal", "Deniz mavisi";
    ColBlue => "Blue", "Mavi";
    ColIndigo => "Indigo", "Çivit mavisi";
    ColViolet => "Violet", "Menekşe";
    ColPurple => "Purple", "Mor";
    ColMagenta => "Magenta", "Eflatun";
    ColBeige => "Beige", "Bej";
    ColLightBrown => "Light brown", "Açık kahverengi";
    ColBrown => "Brown", "Kahverengi";
    ColDarkBrown => "Dark brown", "Koyu kahverengi";
    ColPastelYellow => "Pastel yellow", "Pastel sarı";
    ColPastelGreen => "Pastel green", "Pastel yeşil";
    ColPastelBlue => "Pastel blue", "Pastel mavi";
    ColPastelPurple => "Pastel purple", "Pastel mor";
    ColPastelPink => "Pastel pink", "Pastel pembe";
    ColPastelOrange => "Pastel orange", "Pastel turuncu";
    // Emoji names
    EmoThumbsUp => "thumbs up", "başparmak yukarı";
    EmoThumbsDown => "thumbs down", "başparmak aşağı";
    EmoHeart => "red heart", "kırmızı kalp";
    EmoFire => "fire", "ateş";
    EmoStar => "star", "yıldız";
    EmoCheck => "check mark", "onay işareti";
    EmoCross => "cross mark", "çarpı işareti";
    EmoClap => "clapping hands", "alkışlayan eller";
    EmoEyes => "eyes", "gözler";
    EmoJoy => "face with tears of joy", "sevinç gözyaşları döken yüz";
    EmoSob => "loudly crying face", "hıçkıra hıçkıra ağlayan yüz";
    EmoOpenMouth => "face with open mouth", "ağzı açık yüz";
    EmoSmile => "slightly smiling face", "hafifçe gülümseyen yüz";
    EmoFrown => "slightly frowning face", "hafifçe kaşlarını çatan yüz";
    EmoHeartEyes => "smiling face with heart-eyes", "kalp gözlü gülümseyen yüz";
    EmoRaisedHands => "raising hands", "kaldırılan eller";
    Emo100 => "hundred points", "yüz puan";
    EmoQuestion => "red question mark", "kırmızı soru işareti";
    // Recording player
    PlTrim => "Trim", "Kırp";
    PlTrimTip => "Video trim (Ctrl + E)", "Video kırpma (Ctrl + E)";
    PlApply => "Apply", "Uygula";
    PlApplyTip => "Apply (Enter)", "Uygula (Enter)";
    PlCancelTip => "Cancel (Esc)", "İptal (Esc)";
    PlSaveTip => "Save as (Ctrl + S)", "Farklı kaydet (Ctrl + S)";
    PlCopyTip => "Copy (Ctrl + C)", "Kopyala (Ctrl + C)";
    PlCreateGif => "Create GIF", "GIF oluştur";
    PlCreateGifTip => "Create GIF (Ctrl + G)", "GIF oluştur (Ctrl + G)";
    PlOpenFolder => "Open screen recordings folder", "Ekran kayıtları klasörünü aç";
    PlFolderFailed => "Couldn't open screen recordings folder", "Ekran kayıtları klasörü açılamadı";
    PlPlay => "Play", "Oynat";
    PlPause => "Pause", "Duraklat";
    PlPlayVideo => "Play video", "Videoyu oynat";
    PlVolume => "Volume", "Ses düzeyi";
    PlVolumeSlider => "Volume slider", "Ses düzeyi kaydırıcısı";
    PlMuteTip => "Mute (M)", "Sesi kapat (M)";
    PlUnmuteTip => "Unmute (M)", "Sesi aç (M)";
    PlStartHandle => "Start trim handle", "Başlangıç kırpma tutamacı";
    PlEndHandle => "End trim handle", "Bitiş kırpma tutamacı";
    PlShareDesc => "Share this recording", "Bu kaydı paylaş";
    PlGifQuality => "Quality", "Kalite";
    PlGifHigh => "High", "Yüksek";
    PlGifHighMsg => "Larger file size with a clearer image", "Daha net görüntüyle daha büyük dosya boyutu";
    PlGifLow => "Low", "Düşük";
    PlGifLowMsg => "Smaller file size that's faster to export and copy", "Daha hızlı dışarı aktarılan ve kopyalanan daha küçük dosya boyutu";
    PlGifHighFps => "24 frames/second", "24 kare/saniye";
    PlGifLowFps => "12 frames/second", "12 kare/saniye";
    PlGifInfo => "Size info", "Boyut bilgisi";
    PlGifSeconds => "{0} seconds", "{0} saniye";
    PlGifPixels => "{0} x {1} px", "{0} x {1} piksel";
    PlGifKb => "{0} KB", "{0} KB";
    PlGifMb => "{0} MB", "{0} MB";
    PlGifExport => "Export", "Dışarı aktar";
    PlGifCopy => "Copy", "Kopyala";
    PlGifCancel => "Cancel", "İptal";
    PlGifContinue => "Continue", "Devam";
    PlGifExporting => "Exporting GIF", "GIF dışarı aktarılıyor";
    PlGifCopying => "Copying GIF", "GIF kopyalanıyor";
    PlGifDone => "Done", "Bitti";
    PlGifTooLongTitle => "Export the first 30 seconds to GIF", "İlk 30 saniyeyi GIF olarak dışarı aktar";
    PlGifTooLongMsg => "Your GIF must be 30 seconds or less. Create a GIF using the first 30 seconds of your video.", "GIF'iniz en fazla 30 saniye olmalıdır. Videonuzun ilk 30 saniyesini kullanarak bir GIF oluşturun.";
    PlGifErrorTitle => "Can't export this", "Bu dışarı aktarılamıyor";
    PlGifErrorMsg => "Wait a bit, then try again. If this continues, send us your feedback.", "Biraz bekleyin, sonra yeniden deneyin. Bu durum devam ederse bize geri bildirim gönderin.";
    PlGifGotIt => "Got it", "Anladım";
    PlGifFilter => "GIF", "GIF";
    PlVideoFilter => "MPEG-4 video", "MPEG-4 videosu";
    PlTrimFailed => "Couldn't trim this video", "Bu video kırpılamadı";
    PlOpenFailed => "Couldn't play this video", "Bu video oynatılamadı";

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
    OvRecHelper => "Draw a shape to select recording area", "Kayıt alanını seçmek için bir şekil çizin";
    OvRecStart => "Start", "Başlat";
    OvRecStartTip => "Start recording", "Kaydı başlat";
    OvMicMute => "Mute microphone", "Mikrofonu kapat";
    OvMicUnmute => "Unmute microphone", "Mikrofonu aç";
    OvMute => "Mute", "Sesi kapat";
    OvSysMute => "Mute system audio", "Sistem sesini kapat";
    OvSysUnmute => "Unmute system audio", "Sistem sesini aç";
    OvRecCancelTip => "Cancel recording (Esc)", "Kaydı iptal et (Esc)";

    // --- packaging (installer, updates) ---
    UpdateTitle => "gravesnip {v} is available", "gravesnip {v} kullanıma sunuldu";
    UpdateBody => "Select here to open the release page.", "Sürüm sayfasını açmak için burayı seçin.";
    InstallFailed => "gravesnip couldn't be installed. The previous version, if any, was kept.", "gravesnip yüklenemedi. Varsa önceki sürüm korundu.";
    SetupBusy => "gravesnip is recording or has unsaved work open. Finish or save it, then select Retry.", "gravesnip kayıt yapıyor ya da kaydedilmemiş bir çalışma açık. Bitirin veya kaydedin, ardından Yeniden dene'yi seçin.";
    SetupRunning => "Another gravesnip setup is running. Wait for it to finish.", "Başka bir gravesnip kurulumu çalışıyor. Bitmesini bekleyin.";
    SetupDowngrade => "gravesnip {installed} is already installed. This setup is the older {this}, so nothing was changed.", "gravesnip {installed} zaten yüklü. Bu kurulum daha eski olan {this} sürümü olduğu için hiçbir şey değiştirilmedi.";
    UninstallFailed => "gravesnip couldn't be removed completely.", "gravesnip tamamen kaldırılamadı.";
    UninstallDone => "gravesnip was removed. Win+Shift+S and Print Screen go back to the app Windows picks next, usually Snipping Tool. If Windows asks which app to use, choose Snipping Tool.", "gravesnip kaldırıldı. Win+Shift+S ve Print Screen, Windows'un seçtiği sonraki uygulamaya, genellikle Ekran Alıntısı Aracı'na geri döner. Windows hangi uygulamanın kullanılacağını sorarsa Ekran Alıntısı Aracı'nı seçin.";
    XamlFailed => "gravesnip can't open this window: the Microsoft.UI.Xaml 2.8 framework package is missing or failed to load. Win+Shift+S still works.\n\nOpen the instructions?", "gravesnip bu pencereyi açamıyor: Microsoft.UI.Xaml 2.8 çerçeve paketi eksik ya da yüklenemedi. Win+Shift+S yine de çalışır.\n\nYönergeler açılsın mı?";
    WinUiMissing => "gravesnip is installed, but the Microsoft.UI.Xaml 2.8 framework package was not found. Win+Shift+S works without it; the main window, editor and settings do not.\n\nOpen the instructions?", "gravesnip yüklendi, ancak Microsoft.UI.Xaml 2.8 çerçeve paketi bulunamadı. Win+Shift+S bu paket olmadan da çalışır; ana pencere, düzenleyici ve ayarlar çalışmaz.\n\nYönergeler açılsın mı?";
}
