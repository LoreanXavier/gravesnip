//! Update check logic: version parsing and comparison, the once-a-day
//! rule and reading GitHub's `releases/latest` answer. No I/O here; the
//! request itself lives in the app.

use serde::Deserialize;
use std::cmp::Ordering;

/// The only URL the update check talks to.
pub const LATEST_URL: &str = "https://api.github.com/repos/LoreanXavier/gravesnip/releases/latest";
/// Release pages we are willing to open from a notification.
pub const RELEASES_PREFIX: &str = "https://github.com/LoreanXavier/gravesnip/releases/";

/// Seconds between two checks.
pub const INTERVAL_SECS: u64 = 24 * 60 * 60;

/// A semantic version: `1.2.3`, `v1.2.3`, `1.2.3-beta.1+build.5`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// Dot separated pre-release identifiers; empty for a release.
    pub pre: Vec<String>,
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s
            .strip_prefix('v')
            .or_else(|| s.strip_prefix('V'))
            .unwrap_or(s);
        // Build metadata never affects precedence.
        let s = s.split('+').next()?;
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (s, None),
        };
        let mut it = core.split('.');
        let num = |p: Option<&str>| -> Option<u64> {
            let p = p?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse().ok()
        };
        let major = num(it.next())?;
        let minor = num(it.next())?;
        let patch = num(it.next())?;
        if it.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(p) => {
                let ids: Vec<String> = p.split('.').map(str::to_string).collect();
                if ids.iter().any(|i| {
                    i.is_empty() || !i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) {
                    return None;
                }
                ids
            }
        };
        Some(Version {
            major,
            minor,
            patch,
            pre,
        })
    }
}

fn cmp_pre_id(a: &str, b: &str) -> Ordering {
    let na = a.bytes().all(|c| c.is_ascii_digit());
    let nb = b.bytes().all(|c| c.is_ascii_digit());
    match (na, nb) {
        (true, true) => {
            let (x, y) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        }
        // Numeric identifiers sort below alphanumeric ones.
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A release is newer than any of its pre-releases.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(&o.pre) {
                        let c = cmp_pre_id(a, b);
                        if c != Ordering::Equal {
                            return c;
                        }
                    }
                    self.pre.len().cmp(&o.pre.len())
                }
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// True when `latest` parses and is newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (Version::parse(latest), Version::parse(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Whether a check is due: never checked, a day has passed, or the clock
/// went backwards.
pub fn is_due(now_secs: u64, last_secs: u64) -> bool {
    last_secs == 0 || now_secs < last_secs || now_secs - last_secs >= INTERVAL_SECS
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

#[derive(Deserialize)]
struct Latest {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Reads the `releases/latest` JSON. Returns the release only if it is
/// newer than `current`, is not a draft or pre-release, and its page is
/// on this repository (we never open other URLs from the network).
pub fn newer_release(json: &str, current: &str) -> Option<Release> {
    let l: Latest = serde_json::from_str(json).ok()?;
    if l.draft || l.prerelease || !l.html_url.starts_with(RELEASES_PREFIX) {
        return None;
    }
    if !is_newer(&l.tag_name, current) {
        return None;
    }
    let v = Version::parse(&l.tag_name)?;
    let mut version = format!("{}.{}.{}", v.major, v.minor, v.patch);
    if !v.pre.is_empty() {
        version = format!("{version}-{}", v.pre.join("."));
    }
    Some(Release {
        version,
        url: l.html_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Setup's downgrade check (`is_newer(installed, this)`): a hand-edited
    /// installed version is read as semver; anything that does not parse
    /// never blocks an install.
    #[test]
    fn installed_versions_as_the_downgrade_check_reads_them() {
        assert!(is_newer("v2.0.0", "1.0.0"));
        assert!(is_newer("1.0.1-beta", "1.0.0"));
        assert!(!is_newer("1.0.0-beta", "1.0.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        for junk in ["garbage", "1.0", "1.0.0.5", " ", ""] {
            assert!(!is_newer(junk, "1.0.0"), "{junk:?}");
        }
    }

    #[test]
    fn parse_forms() {
        let v = Version::parse("v1.2.3").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (1, 2, 3));
        assert!(v.pre.is_empty());
        let v = Version::parse("1.0.0-beta.2+exp.sha.5114f85").unwrap();
        assert_eq!(v.pre, vec!["beta", "2"]);
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.x.3",
            "v",
            "1.2.3-",
            "1.2.3-a..b",
            " 1. 2.3",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn compare() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("1.1.0", "1.0.9"));
        assert!(is_newer("2.0.0", "1.99.99"));
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(!is_newer("v1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        // pre-releases
        assert!(is_newer("1.0.0", "1.0.0-rc.1"));
        assert!(!is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(is_newer("1.0.0-rc.2", "1.0.0-rc.1"));
        assert!(is_newer("1.0.0-rc.10", "1.0.0-rc.9"));
        assert!(is_newer("1.0.0-beta", "1.0.0-alpha"));
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha"));
        assert!(is_newer("1.0.0-alpha.beta", "1.0.0-alpha.1"));
        // build metadata is ignored
        assert!(!is_newer("1.0.0+2", "1.0.0+1"));
        // garbage never counts as newer
        assert!(!is_newer("latest", "1.0.0"));
        assert!(!is_newer("1.0.1", "garbage"));
    }

    #[test]
    fn once_a_day() {
        assert!(is_due(1_000, 0));
        assert!(!is_due(1_000 + INTERVAL_SECS - 1, 1_000));
        assert!(is_due(1_000 + INTERVAL_SECS, 1_000));
        assert!(is_due(500, 1_000));
    }

    #[test]
    fn release_json() {
        let j = |tag: &str, url: &str, pre: bool| {
            format!(
                r#"{{"tag_name":"{tag}","html_url":"{url}","draft":false,"prerelease":{pre},"name":"x","assets":[]}}"#
            )
        };
        let ok = "https://github.com/LoreanXavier/gravesnip/releases/tag/v1.2.0";
        assert_eq!(
            newer_release(&j("v1.2.0", ok, false), "1.0.0"),
            Some(Release {
                version: "1.2.0".into(),
                url: ok.into()
            })
        );
        assert_eq!(newer_release(&j("v1.0.0", ok, false), "1.0.0"), None);
        assert_eq!(newer_release(&j("v1.2.0", ok, true), "1.0.0"), None);
        assert_eq!(
            newer_release(&j("v1.2.0", "https://example.com/x", false), "1.0.0"),
            None
        );
        assert_eq!(newer_release(r#"{"message":"Not Found"}"#, "1.0.0"), None);
        assert_eq!(newer_release("not json", "1.0.0"), None);
    }
}
