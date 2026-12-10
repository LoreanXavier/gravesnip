//! What a decoded QR code holds, which decides its buttons: a link (open,
//! copy), an email address (send, copy), a phone number (call, copy) or
//! plain text (copy).

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    /// http(s) URL, opened in the browser.
    Url(String),
    /// Address only, without the mailto: prefix.
    Email(String),
    /// Number only, without the tel: prefix.
    Phone(String),
    Text(String),
}

impl Payload {
    pub fn classify(raw: &str) -> Payload {
        let t = raw.trim();
        let lower = t.to_ascii_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && !t.contains(char::is_whitespace)
        {
            return Payload::Url(t.to_string());
        }
        if lower.starts_with("www.") && !t.contains(char::is_whitespace) && t.len() > 5 {
            return Payload::Url(format!("https://{t}"));
        }
        if let Some(rest) = strip_prefix_ci(t, "mailto:") {
            let addr = rest.split('?').next().unwrap_or("");
            return Payload::Email(addr.to_string());
        }
        if let Some(rest) = strip_prefix_ci(t, "matmsg:to:") {
            return Payload::Email(rest.split(';').next().unwrap_or("").to_string());
        }
        if let Some(rest) = strip_prefix_ci(t, "tel:") {
            return Payload::Phone(rest.to_string());
        }
        if super::redact::find_emails(t)
            .first()
            .is_some_and(|r| r.start == 0 && r.end == t.len())
        {
            return Payload::Email(t.to_string());
        }
        if super::redact::find_phones(t)
            .first()
            .is_some_and(|r| r.start == 0 && r.end == t.len())
        {
            return Payload::Phone(t.to_string());
        }
        Payload::Text(t.to_string())
    }

    /// The text that "copy" puts on the clipboard.
    pub fn text(&self) -> &str {
        match self {
            Payload::Url(s) | Payload::Email(s) | Payload::Phone(s) | Payload::Text(s) => s,
        }
    }

    /// The URI the primary action opens, if any.
    pub fn open_uri(&self) -> Option<String> {
        match self {
            Payload::Url(u) => Some(u.clone()),
            Payload::Email(e) => Some(format!("mailto:{e}")),
            Payload::Phone(p) => Some(format!(
                "tel:{}",
                p.chars()
                    .filter(|c| c.is_ascii_digit() || *c == '+')
                    .collect::<String>()
            )),
            Payload::Text(_) => None,
        }
    }
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    (s.len() >= p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p))
        .then(|| &s[p.len()..])
}

/// Shortens a payload for a menu item ("Open {0}"): at most `max` chars.
pub fn preview(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut o: String = s.chars().take(max.saturating_sub(1)).collect();
    o.push('…');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify() {
        assert_eq!(
            Payload::classify("https://example.com/a?b"),
            Payload::Url("https://example.com/a?b".into())
        );
        assert_eq!(
            Payload::classify("www.example.com"),
            Payload::Url("https://www.example.com".into())
        );
        assert_eq!(
            Payload::classify("MAILTO:a@b.com?subject=x"),
            Payload::Email("a@b.com".into())
        );
        assert_eq!(
            Payload::classify("a@b.com"),
            Payload::Email("a@b.com".into())
        );
        assert_eq!(
            Payload::classify("tel:+15551234567"),
            Payload::Phone("+15551234567".into())
        );
        assert_eq!(
            Payload::classify("+1 555 123 4567"),
            Payload::Phone("+1 555 123 4567".into())
        );
        assert_eq!(
            Payload::classify("hello world"),
            Payload::Text("hello world".into())
        );
        assert_eq!(
            Payload::classify("javascript:alert(1)"),
            Payload::Text("javascript:alert(1)".into())
        );
    }

    #[test]
    fn uris() {
        assert_eq!(
            Payload::Phone("+1 (555) 123".into()).open_uri().unwrap(),
            "tel:+1555123"
        );
        assert_eq!(Payload::Text("x".into()).open_uri(), None);
        assert_eq!(preview("abcdef", 4), "abc…");
        assert_eq!(preview("abc", 4), "abc");
    }
}
