//! Quick redaction: finds email addresses and phone numbers in recognised
//! text. Matching runs on each OCR line (words joined by single spaces) and
//! the result is mapped back to word indices, because the boxes to black
//! out are per word.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Email,
    Phone,
}

fn is_local(c: char) -> bool {
    c.is_alphanumeric() || "._%+-'".contains(c)
}

fn is_domain(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '.'
}

/// Byte ranges of email addresses in `s`.
pub fn find_emails(s: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (i, &(_, c)) in chars.iter().enumerate() {
        if c != '@' {
            continue;
        }
        let mut l = i;
        while l > 0 && is_local(chars[l - 1].1) {
            l -= 1;
        }
        // Local part must not start or end with a dot.
        while l < i && chars[l].1 == '.' {
            l += 1;
        }
        let mut r = i + 1;
        while r < chars.len() && is_domain(chars[r].1) {
            r += 1;
        }
        // Trailing dots and hyphens are punctuation, not domain.
        while r > i + 1 && matches!(chars[r - 1].1, '.' | '-') {
            r -= 1;
        }
        if l == i || r == i + 1 {
            continue;
        }
        let domain: String = chars[i + 1..r].iter().map(|c| c.1).collect();
        let Some((_, tld)) = domain.rsplit_once('.') else {
            continue;
        };
        if tld.chars().count() < 2
            || !tld.chars().all(char::is_alphabetic)
            || domain.starts_with('.')
            || domain.contains("..")
        {
            continue;
        }
        let start = chars[l].0;
        let end = if r < chars.len() { chars[r].0 } else { s.len() };
        if out.last().is_some_and(|p: &Range<usize>| p.end > start) {
            continue;
        }
        out.push(start..end);
    }
    out
}

/// Byte ranges of phone numbers in `s`: 7 to 15 digits, optionally
/// starting with +, grouped by spaces, dots, hyphens, slashes or
/// parentheses. Runs that look like dates or times (2026-12-10, 10:45)
/// are skipped.
pub fn find_phones(s: &str) -> Vec<Range<usize>> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let starts = c.is_ascii_digit()
            || ((c == b'+' || c == b'(')
                && b.get(i + 1)
                    .is_some_and(|n| n.is_ascii_digit() || *n == b'('));
        // Must not continue a word or a number.
        let prev_ok =
            i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'@' || b[i - 1] == b'.');
        if !starts || !prev_ok {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut digits = 0;
        let mut last_digit = i;
        let mut seps = 0;
        let mut open = 0i32;
        while j < b.len() {
            let c = b[j];
            if c.is_ascii_digit() {
                digits += 1;
                last_digit = j;
            } else if c == b'(' {
                open += 1;
                seps += 1;
            } else if c == b')' {
                if open == 0 {
                    break;
                }
                open -= 1;
                seps += 1;
            } else if c == b'+' && j == i {
            } else if matches!(c, b' ' | b'-' | b'.' | b'/') {
                // A separator must be followed by more of the number.
                let next = b.get(j + 1).copied().unwrap_or(0);
                if !(next.is_ascii_digit() || next == b'(' || (c == b' ' && next == b'-')) {
                    break;
                }
                seps += 1;
            } else {
                break;
            }
            j += 1;
        }
        let mut end = last_digit + 1;
        // Include a closing parenthesis right after the last digit.
        if b.get(end) == Some(&b')') && s[i..end].contains('(') {
            end += 1;
        }
        let after_ok = end >= b.len() || !b[end].is_ascii_alphanumeric();
        let text = &s[i..end];
        let datey = looks_like_date(text);
        let grouped = seps > 0 || text.starts_with('+') || digits >= 10;
        if (7..=15).contains(&digits) && after_ok && grouped && !datey {
            out.push(i..end);
            i = end;
        } else {
            i = j.max(i + 1);
        }
    }
    out
}

fn looks_like_date(t: &str) -> bool {
    let parts: Vec<&str> = t.split(['-', '/', '.']).collect();
    if parts.len() == 3 && !t.contains(' ') && !t.contains('(') && !t.starts_with('+') {
        let lens: Vec<usize> = parts.iter().map(|p| p.len()).collect();
        return matches!(
            lens.as_slice(),
            [4, 1..=2, 1..=2] | [1..=2, 1..=2, 4] | [1..=2, 1..=2, 2]
        );
    }
    false
}

/// Indices of `words` covered by matches of `cat`, given the words of one
/// OCR line. Each word counts once.
pub fn words_to_redact(words: &[&str], cat: Category) -> Vec<usize> {
    let mut line = String::new();
    let mut spans = Vec::with_capacity(words.len());
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            line.push(' ');
        }
        let s = line.len();
        line.push_str(w);
        spans.push(s..line.len());
    }
    let hits = match cat {
        Category::Email => find_emails(&line),
        Category::Phone => find_phones(&line),
    };
    let mut out: Vec<usize> = spans
        .iter()
        .enumerate()
        .filter(|(_, sp)| hits.iter().any(|h| h.start < sp.end && sp.start < h.end))
        .map(|(i, _)| i)
        .collect();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emails(s: &str) -> Vec<&str> {
        find_emails(s).into_iter().map(|r| &s[r]).collect()
    }

    fn phones(s: &str) -> Vec<&str> {
        find_phones(s).into_iter().map(|r| &s[r]).collect()
    }

    #[test]
    fn email_matching() {
        assert_eq!(
            emails("Contact: john.doe@example.com, thanks"),
            vec!["john.doe@example.com"]
        );
        assert_eq!(
            emails("a@b.co and x_y+z@sub.mail.org."),
            vec!["a@b.co", "x_y+z@sub.mail.org"]
        );
        assert!(emails("not an @ email").is_empty());
        assert!(emails("user@localhost").is_empty());
        assert!(emails("user@host.c0m").is_empty());
        assert_eq!(emails("ayşe@örnek.com.tr"), vec!["ayşe@örnek.com.tr"]);
    }

    #[test]
    fn phone_matching() {
        assert_eq!(
            phones("Phone: +1 (555) 123-4567"),
            vec!["+1 (555) 123-4567"]
        );
        assert_eq!(phones("call 0532 123 45 67 now"), vec!["0532 123 45 67"]);
        assert_eq!(phones("tel 555.123.4567."), vec!["555.123.4567"]);
        assert_eq!(phones("+905321234567"), vec!["+905321234567"]);
        assert_eq!(phones("(212) 555-0100"), vec!["(212) 555-0100"]);
        assert!(phones("on 2026-12-10 at 10:45").is_empty());
        assert!(phones("12/10/2026").is_empty());
        assert!(phones("order 12345").is_empty());
        assert!(phones("version 1.2.3").is_empty());
        assert!(phones("abc1234567").is_empty());
    }

    #[test]
    fn words_mapping() {
        let w = ["Phone:", "+1", "(555)", "123-4567"];
        assert_eq!(words_to_redact(&w, Category::Phone), vec![1, 2, 3]);
        assert!(words_to_redact(&w, Category::Email).is_empty());
        let w = ["Contact:", "john.doe@example.com"];
        assert_eq!(words_to_redact(&w, Category::Email), vec![1]);
    }
}
