//! Parser for the `ms-screenclip` and `ms-screensketch` protocols.
//!
//! Two families exist:
//! * the documented launch API, `ms-screenclip://capture/image?...`,
//!   `ms-screenclip://capture/video?...` and `ms-screenclip://discover?...`;
//! * the shell forms Windows itself sends, for example
//!   `ms-screenclip:///?source=HotKey` from Win+Shift+S and
//!   `ms-screenclip:///?source=PrintScreen` from the PrtScn key.
//!
//! Names are case insensitive and parameters may come in any order.

use crate::pct;

pub const SUPPORTED_VERSIONS: [&str; 3] = ["1.0", "1.1", "1.2"];
pub const DEFAULT_VERSION: &str = "1.2";

/// Capture mode, also the initially selected mode on the overlay toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Rectangle,
    Window,
    Freeform,
    Fullscreen,
    RectangleRecord,
}

/// Set of modes the toolbar is allowed to offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModeSet(u8);

impl ModeSet {
    pub const EMPTY: ModeSet = ModeSet(0);
    pub const SNIP_ALL: ModeSet = ModeSet(0b0_1111);
    pub const RECORD_ALL: ModeSet = ModeSet(0b1_0000);
    pub const ALL: ModeSet = ModeSet(0b1_1111);

    fn bit(m: Mode) -> u8 {
        match m {
            Mode::Rectangle => 1,
            Mode::Window => 2,
            Mode::Freeform => 4,
            Mode::Fullscreen => 8,
            Mode::RectangleRecord => 16,
        }
    }
    pub fn only(m: Mode) -> Self {
        ModeSet(Self::bit(m))
    }
    pub fn insert(&mut self, m: Mode) {
        self.0 |= Self::bit(m);
    }
    pub fn contains(self, m: Mode) -> bool {
        self.0 & Self::bit(m) != 0
    }
    pub fn union(self, o: ModeSet) -> ModeSet {
        ModeSet(self.0 | o.0)
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Who started the capture when Windows launched us through the shell form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    HotKey,
    PrintScreen,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Common {
    pub redirect_uri: Option<String>,
    pub user_agent: Option<String>,
    pub api_version: String,
    /// `None` means the caller did not send one and we must generate it.
    pub correlation_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// `capture/image` or `capture/video` from the launch API.
    Capture {
        video: bool,
        mode: Mode,
        enabled: ModeSet,
        auto_save: bool,
        common: Common,
    },
    /// `discover`: report capabilities to `redirect_uri`, show no UI.
    Discover { common: Common },
    /// Shell launch (hotkey, PrtScn, plain protocol activation).
    Shell {
        source: Option<Source>,
        /// Optional legacy hints: initial mode and delay in seconds.
        mode: Option<Mode>,
        delay_seconds: Option<u32>,
    },
    /// `ms-screensketch:` and `ms-screenclip:edit`: open the editor,
    /// optionally with a file or shared access token.
    Edit {
        file: Option<String>,
        token: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Success = 200,
    BadRequest = 400,
    Timeout = 408,
    Cancelled = 499,
    Internal = 500,
    NotImplemented = 501,
}

impl Status {
    pub fn reason(self) -> &'static str {
        match self {
            Status::Success => "Success",
            Status::BadRequest => "Bad Request - Invalid or Missing Parameters",
            Status::Timeout => "Request Timeout - Operation Took Too Long",
            Status::Cancelled => "Client Closed Request - User Cancelled the Snip",
            Status::Internal => "Internal Server Error - Processing Failed",
            Status::NotImplemented => "Not Implemented",
        }
    }
}

/// A parse failure still carries enough to answer the caller with 400.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadRequest {
    pub why: &'static str,
    pub redirect_uri: Option<String>,
    pub correlation_id: Option<String>,
}

struct Parts {
    scheme: String,
    host: String,
    path: String,
    query: Vec<(String, Option<String>)>,
}

fn split(uri: &str) -> Option<Parts> {
    let uri = uri.trim();
    let colon = uri.find(':')?;
    let scheme = uri[..colon].to_ascii_lowercase();
    let mut rest = &uri[colon + 1..];
    // Fragments are not part of any request form.
    if let Some(h) = rest.find('#') {
        rest = &rest[..h];
    }
    let (before_q, q) = match rest.find('?') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let (host, path) = if let Some(auth) = before_q.strip_prefix("//") {
        match auth.find('/') {
            Some(i) => (auth[..i].to_string(), auth[i..].to_string()),
            None => (auth.to_string(), String::new()),
        }
    } else {
        // Opaque form like `ms-screenclip:edit`.
        (String::new(), before_q.to_string())
    };
    let query = q
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| match kv.find('=') {
            Some(i) => (
                pct::decode(&kv[..i]).to_ascii_lowercase(),
                Some(pct::decode(&kv[i + 1..])),
            ),
            None => (pct::decode(kv).to_ascii_lowercase(), None),
        })
        .collect();
    Some(Parts {
        scheme,
        host: host.to_ascii_lowercase(),
        path: path.trim_end_matches('/').to_ascii_lowercase(),
        query,
    })
}

fn get<'a>(q: &'a [(String, Option<String>)], k: &str) -> Option<&'a Option<String>> {
    q.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}

fn get_val(q: &[(String, Option<String>)], k: &str) -> Option<String> {
    get(q, k).and_then(|v| v.clone())
}

/// Rules from the launch API page: no UNC, no surrounding whitespace,
/// no control characters, no fragment, and no loop back into us.
pub fn redirect_uri_is_valid(r: &str) -> bool {
    if r.is_empty() || r.trim() != r || r.contains('#') || r.starts_with("\\\\") {
        return false;
    }
    if r.chars().any(|c| c.is_control()) {
        return false;
    }
    let Some(colon) = r.find(':') else {
        return false;
    };
    let scheme = r[..colon].to_ascii_lowercase();
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return false;
    }
    !matches!(
        scheme.as_str(),
        "ms-screenclip" | "ms-screensketch" | "file" | "http" | "https"
    )
}

fn parse_mode_name(s: &str) -> Option<ModeSet> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "rectanglesnip" => ModeSet::only(Mode::Rectangle),
        "windowsnip" => ModeSet::only(Mode::Window),
        "freeformsnip" => ModeSet::only(Mode::Freeform),
        "fullscreensnip" => ModeSet::only(Mode::Fullscreen),
        "snippingallmodes" => ModeSet::SNIP_ALL,
        "rectanglerecord" => ModeSet::only(Mode::RectangleRecord),
        "recordallmodes" => ModeSet::RECORD_ALL,
        "all" => ModeSet::ALL,
        _ => return None,
    })
}

fn legacy_mode(s: &str) -> Option<Mode> {
    Some(match s.to_ascii_lowercase().as_str() {
        "rectangle" | "rectanglesnip" => Mode::Rectangle,
        "freeform" | "freeformsnip" => Mode::Freeform,
        "window" | "windowsnip" => Mode::Window,
        "fullscreen" | "fullscreensnip" | "full" => Mode::Fullscreen,
        "video" | "recording" | "rectanglerecord" => Mode::RectangleRecord,
        _ => return None,
    })
}

pub fn parse(uri: &str) -> Result<Request, BadRequest> {
    let p = split(uri).ok_or(BadRequest {
        why: "not a uri",
        redirect_uri: None,
        correlation_id: None,
    })?;
    let q = &p.query;
    let redirect = get_val(q, "redirect-uri");
    let corr = get_val(q, "x-request-correlation-id");
    let bad = |why| BadRequest {
        why,
        redirect_uri: redirect.clone(),
        correlation_id: corr.clone(),
    };

    if p.scheme == "ms-screensketch" || (p.host.is_empty() && p.path == "edit") {
        return Ok(Request::Edit {
            file: get_val(q, "filepath").or_else(|| get_val(q, "file")),
            token: get_val(q, "sharedaccesstoken").or_else(|| get_val(q, "token")),
        });
    }
    if p.scheme != "ms-screenclip" {
        return Err(bad("unknown scheme"));
    }

    let common = || -> Result<Common, BadRequest> {
        let v = match get(q, "api-version") {
            None => DEFAULT_VERSION.to_string(),
            Some(Some(v)) if SUPPORTED_VERSIONS.contains(&v.as_str()) => v.clone(),
            Some(_) => return Err(bad("unsupported api-version")),
        };
        if let Some(r) = &redirect {
            if !redirect_uri_is_valid(r) {
                return Err(bad("invalid redirect-uri"));
            }
        }
        Ok(Common {
            redirect_uri: redirect.clone(),
            user_agent: get_val(q, "user-agent"),
            api_version: v,
            correlation_id: corr.clone(),
        })
    };

    match (p.host.as_str(), p.path.as_str()) {
        ("discover", "") => {
            let c = common()?;
            if c.redirect_uri.is_none() {
                return Err(bad("discover needs redirect-uri"));
            }
            Ok(Request::Discover { common: c })
        }
        ("capture", "/image") | ("capture", "/video") => {
            let c = common()?;
            let video = p.path == "/video";
            let mut flags = Vec::new();
            for (name, mode) in [
                ("rectangle", Mode::Rectangle),
                ("freeform", Mode::Freeform),
                ("window", Mode::Window),
            ] {
                match get(q, name) {
                    None => {}
                    Some(None) => flags.push(mode),
                    Some(Some(_)) if video => {}
                    Some(Some(_)) => return Err(bad("mode flag must not carry a value")),
                }
            }
            let mode = if video {
                Mode::RectangleRecord
            } else {
                match flags.as_slice() {
                    [m] => *m,
                    [] => return Err(bad("missing mode")),
                    _ => return Err(bad("more than one mode")),
                }
            };
            let mut enabled = ModeSet::only(mode);
            if let Some(list) = get(q, "enabledmodes") {
                let Some(list) = list else {
                    return Err(bad("enabledModes needs a value"));
                };
                for name in list.split(',') {
                    match parse_mode_name(name) {
                        Some(s) => enabled = enabled.union(s),
                        None => return Err(bad("unknown enabledModes value")),
                    }
                }
            }
            let auto_save = match get(q, "auto-save") {
                None => false,
                Some(None) => true,
                Some(Some(_)) => return Err(bad("auto-save is a flag")),
            };
            Ok(Request::Capture {
                video,
                mode,
                enabled,
                auto_save,
                common: c,
            })
        }
        ("", _) | ("capture", "") => {
            // Shell activation. Unknown extra keys are ignored on purpose:
            // Windows adds new ones between releases.
            let source = get_val(q, "source").map(|s| match s.to_ascii_lowercase().as_str() {
                "hotkey" => Source::HotKey,
                "printscreen" => Source::PrintScreen,
                _ => Source::Other(s),
            });
            let mode = get_val(q, "clippingmode")
                .or_else(|| get_val(q, "mode"))
                .and_then(|m| legacy_mode(&m));
            let delay_seconds = get_val(q, "delayinseconds")
                .or_else(|| get_val(q, "delay"))
                .and_then(|d| d.parse::<u32>().ok())
                .map(|d| d.min(10));
            Ok(Request::Shell {
                source,
                mode,
                delay_seconds,
            })
        }
        _ => Err(bad("unknown request path")),
    }
}

/// Builds the callback URI. Existing query parameters of the redirect URI
/// are kept and ours are appended.
pub fn response_uri(
    redirect: &str,
    status: Status,
    correlation_id: &str,
    file_access_token: Option<&str>,
    discover_json: Option<&str>,
) -> String {
    let mut s = String::from(redirect);
    s.push(if redirect.contains('?') { '&' } else { '?' });
    s.push_str(&format!(
        "code={}&reason={}&x-request-correlation-id={}",
        status as u16,
        pct::encode(status.reason()),
        pct::encode(correlation_id)
    ));
    if let Some(t) = file_access_token {
        s.push_str("&file-access-token=");
        s.push_str(&pct::encode(t));
    }
    if let Some(d) = discover_json {
        s.push_str("&discover=");
        s.push_str(&pct::encode(d));
    }
    s
}

/// Capabilities document returned by `discover`.
pub fn discover_json() -> String {
    serde_json::json!({
        "version": 1.2,
        "defaultVersion": 1.2,
        "supportedVersions": [1.0, 1.1, 1.2],
        "capabilities": [
            {
                "path": "/capture/image",
                "methods": ["GET"],
                "parameters": ["rectangle", "freeform", "window"],
                "description": "Captures an image with the selected mode."
            },
            {
                "path": "/capture/video",
                "methods": ["GET"],
                "parameters": [],
                "description": "Records a region of the screen."
            }
        ]
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(uri: &str) -> (bool, Mode, ModeSet, bool, Common) {
        match parse(uri).unwrap() {
            Request::Capture {
                video,
                mode,
                enabled,
                auto_save,
                common,
            } => (video, mode, enabled, auto_save, common),
            r => panic!("not a capture: {r:?}"),
        }
    }

    #[test]
    fn shell_forms_from_windows() {
        assert_eq!(
            parse("ms-screenclip:///?source=HotKey").unwrap(),
            Request::Shell {
                source: Some(Source::HotKey),
                mode: None,
                delay_seconds: None
            }
        );
        assert_eq!(
            parse("ms-screenclip:///?source=PrintScreen").unwrap(),
            Request::Shell {
                source: Some(Source::PrintScreen),
                mode: None,
                delay_seconds: None
            }
        );
        assert!(matches!(
            parse("ms-screenclip:").unwrap(),
            Request::Shell { source: None, .. }
        ));
        assert!(matches!(
            parse("ms-screenclip:?clippingMode=Window&delayInSeconds=3").unwrap(),
            Request::Shell {
                mode: Some(Mode::Window),
                delay_seconds: Some(3),
                ..
            }
        ));
        assert!(matches!(
            parse("MS-SCREENCLIP:?source=hotkey&newthing=1").unwrap(),
            Request::Shell {
                source: Some(Source::HotKey),
                ..
            }
        ));
    }

    #[test]
    fn documented_positive_vectors() {
        let (v, m, e, a, c) =
            cap("ms-screenclip://capture/image?rectangle&user-agent=MyApp&redirect-uri=my-app://response");
        assert!(!v && !a);
        assert_eq!(m, Mode::Rectangle);
        assert_eq!(e, ModeSet::only(Mode::Rectangle));
        assert_eq!(c.redirect_uri.as_deref(), Some("my-app://response"));
        assert_eq!(c.user_agent.as_deref(), Some("MyApp"));
        assert_eq!(c.api_version, "1.2");

        assert_eq!(
            cap("ms-screenclip://capture/image?freeform&redirect-uri=my-app://r").1,
            Mode::Freeform
        );
        assert_eq!(
            cap("ms-screenclip://capture/image?window&redirect-uri=my-app://r").1,
            Mode::Window
        );

        let (v, m, ..) =
            cap("ms-screenclip://capture/video?user-agent=MyApp&redirect-uri=my-app://response");
        assert!(v);
        assert_eq!(m, Mode::RectangleRecord);

        assert!(cap("ms-screenclip://capture/image?rectangle&auto-save&redirect-uri=my-app://r").3);
        assert_eq!(
            cap("ms-screenclip://capture/image?rectangle&enabledModes=All&redirect-uri=my-app://r")
                .2,
            ModeSet::ALL
        );
        let e = cap("ms-screenclip://capture/image?rectangle&enabledModes=RectangleSnip,WindowSnip&redirect-uri=my-app://r").2;
        assert!(
            e.contains(Mode::Window) && e.contains(Mode::Rectangle) && !e.contains(Mode::Freeform)
        );
        // The URI's own mode is always enabled.
        let e = cap("ms-screenclip://capture/image?freeform&enabledModes=RectangleSnip,RectangleRecord&redirect-uri=my-app://r").2;
        assert!(e.contains(Mode::Freeform) && e.contains(Mode::RectangleRecord));
        assert_eq!(
            cap("ms-screenclip://capture/image?rectangle&enabledModes=SnippingAllModes").2,
            ModeSet::SNIP_ALL
        );
        let (.., c) = cap("ms-screenclip://capture/image?rectangle&redirect-uri=my-app://capture-response&x-request-correlation-id=aaaa0000-bb11-2222-33cc-444444dddddd");
        assert_eq!(
            c.correlation_id.as_deref(),
            Some("aaaa0000-bb11-2222-33cc-444444dddddd")
        );
    }

    #[test]
    fn case_and_order_insensitive() {
        let (_, m, ..) =
            cap("MS-SCREENCLIP://CAPTURE/IMAGE?Redirect-Uri=my-app://r&WINDOW&Api-Version=1.0");
        assert_eq!(m, Mode::Window);
    }

    #[test]
    fn negative_vectors() {
        for u in [
            "ms-screenclip://capture/image?user-agent=MyApp",
            "ms-screenclip://capture/image?rectangle&freeform",
            "ms-screenclip://capture/image?rectangle=x",
            "ms-screenclip://capture/image?rectangle&api-version=1.15",
            "ms-screenclip://capture/image?rectangle&api-version=1.0abc",
            "ms-screenclip://capture/image?rectangle&enabledModes=Bogus",
            "ms-screenclip://capture/image?rectangle&redirect-uri=ms-screenclip://capture/image",
            "ms-screenclip://capture/image?rectangle&redirect-uri=%5C%5Cserver%5Cshare",
            "ms-screenclip://discover?user-agent=x",
            "ms-screenclip://capture/gif?rectangle",
            "https://example.com",
        ] {
            assert!(parse(u).is_err(), "{u} should fail");
        }
        let e = parse(
            "ms-screenclip://capture/image?redirect-uri=my-app://r&x-request-correlation-id=abc",
        )
        .unwrap_err();
        assert_eq!(e.redirect_uri.as_deref(), Some("my-app://r"));
        assert_eq!(e.correlation_id.as_deref(), Some("abc"));
    }

    #[test]
    fn redirect_rules() {
        assert!(redirect_uri_is_valid("my-app://response"));
        assert!(redirect_uri_is_valid("my-app://response?keep=1"));
        assert!(!redirect_uri_is_valid("my-app://response#section"));
        assert!(!redirect_uri_is_valid(" my-app://response"));
        assert!(!redirect_uri_is_valid("my-app://res\u{7}ponse"));
        assert!(!redirect_uri_is_valid("\\\\host\\share"));
        assert!(!redirect_uri_is_valid("ms-screensketch:edit"));
        assert!(!redirect_uri_is_valid("noscheme"));
    }

    #[test]
    fn discover_and_edit() {
        assert!(matches!(
            parse("ms-screenclip://discover?user-agent=MyApp&redirect-uri=my-app://response")
                .unwrap(),
            Request::Discover { .. }
        ));
        assert_eq!(
            parse("ms-screensketch:edit?source=x&filePath=C%3A%5Ca.png").unwrap(),
            Request::Edit {
                file: Some("C:\\a.png".into()),
                token: None
            }
        );
        assert!(matches!(
            parse("ms-screenclip:edit?sharedAccessToken=T").unwrap(),
            Request::Edit { token: Some(_), .. }
        ));
        let v: serde_json::Value = serde_json::from_str(&discover_json()).unwrap();
        assert_eq!(v["supportedVersions"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn response_vectors() {
        assert_eq!(
            response_uri("my-app://response", Status::Success, "aaaa0000-bb11-2222-33cc-444444dddddd", Some("cccc2222-dd33-4444-55ee-666666ffffff"), None),
            "my-app://response?code=200&reason=Success&x-request-correlation-id=aaaa0000-bb11-2222-33cc-444444dddddd&file-access-token=cccc2222-dd33-4444-55ee-666666ffffff"
        );
        assert_eq!(
            response_uri("my-app://response", Status::Cancelled, "bbbb1111-cc22-3333-44dd-555555eeeeee", None, None),
            "my-app://response?code=499&reason=Client%20Closed%20Request%20-%20User%20Cancelled%20the%20Snip&x-request-correlation-id=bbbb1111-cc22-3333-44dd-555555eeeeee"
        );
        assert!(
            response_uri("my-app://r?keep=1", Status::BadRequest, "x", None, None)
                .starts_with("my-app://r?keep=1&code=400&")
        );
    }
}
