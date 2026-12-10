//! Noticing that Win+Shift+S stopped opening gravesnip.
//!
//! The resident looks at the `ms-screenclip` default at startup, whenever
//! the shell announces an association change, and once an hour. This state
//! machine turns those looks into at most one prompt per loss:
//!
//! - a loss is a change from "ours" to "not ours"; never having been the
//!   default is the first-run prompt's business, not this one's;
//! - a single "not ours" only schedules a second look (setup rewrites the
//!   keys, Windows may answer from a half-written state); the prompt
//!   comes only if the second look agrees;
//! - after the prompt, nothing more until gravesnip is the default again;
//! - "Don't ask again" turns it off for good.
//!
//! `was_default` and `never_ask` live in the settings file, so a loss
//! while gravesnip was not running is noticed at the next start.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Watch {
    /// Last settled look said gravesnip is the default.
    pub was_default: bool,
    /// The user chose "Don't ask again".
    pub never_ask: bool,
    /// One "not ours" seen, waiting for the second look.
    pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Look again in a few seconds before saying anything.
    LookAgain,
    /// Show the one prompt for this loss.
    Prompt,
}

impl Watch {
    pub fn new(was_default: bool, never_ask: bool) -> Watch {
        Watch {
            was_default,
            never_ask,
            pending: false,
        }
    }

    /// Feeds one look at the current default.
    pub fn observe(&mut self, ours: bool) -> Step {
        if ours {
            self.was_default = true;
            self.pending = false;
            return Step::Nothing;
        }
        if !self.was_default {
            self.pending = false;
            return Step::Nothing;
        }
        if !self.pending {
            self.pending = true;
            return Step::LookAgain;
        }
        self.pending = false;
        self.was_default = false;
        if self.never_ask {
            Step::Nothing
        } else {
            Step::Prompt
        }
    }
}

/// What a protocol's current default (a ProgID from QueryCurrentDefault)
/// means for us. `alias_ours` says whether a legacy alias ProgID of ours
/// opens our registered exe (see `gravesnip::legacy`).
pub fn is_ours(current: Option<&str>, own_progid: &str, alias_ours: impl Fn(&str) -> bool) -> bool {
    match current {
        Some(p) => p.eq_ignore_ascii_case(own_progid) || alias_ours(p),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_prompt_per_loss_after_a_second_look() {
        let mut w = Watch::new(false, false);
        // Never the default: silent.
        assert_eq!(w.observe(false), Step::Nothing);
        assert_eq!(w.observe(false), Step::Nothing);
        // Picked.
        assert_eq!(w.observe(true), Step::Nothing);
        assert!(w.was_default);
        // Lost: one look is not enough.
        assert_eq!(w.observe(false), Step::LookAgain);
        assert!(w.was_default);
        assert_eq!(w.observe(false), Step::Prompt);
        assert!(!w.was_default);
        // Still lost: no second prompt, even across restarts.
        assert_eq!(w.observe(false), Step::Nothing);
        let mut again = Watch::new(w.was_default, w.never_ask);
        assert_eq!(again.observe(false), Step::Nothing);
        // Back, then lost again: a new loss, a new prompt.
        assert_eq!(again.observe(true), Step::Nothing);
        assert_eq!(again.observe(false), Step::LookAgain);
        assert_eq!(again.observe(false), Step::Prompt);
    }

    #[test]
    fn a_blip_is_not_a_loss() {
        let mut w = Watch::new(true, false);
        assert_eq!(w.observe(false), Step::LookAgain);
        assert_eq!(w.observe(true), Step::Nothing);
        assert_eq!(w.observe(false), Step::LookAgain);
        assert!(w.was_default);
    }

    #[test]
    fn lost_while_not_running_is_noticed_at_start() {
        let mut w = Watch::new(true, false);
        assert_eq!(w.observe(false), Step::LookAgain);
        assert_eq!(w.observe(false), Step::Prompt);
    }

    #[test]
    fn never_ask_stays_silent_but_keeps_track() {
        let mut w = Watch::new(true, true);
        assert_eq!(w.observe(false), Step::LookAgain);
        assert_eq!(w.observe(false), Step::Nothing);
        assert!(!w.was_default);
        assert_eq!(w.observe(true), Step::Nothing);
        assert!(w.was_default);
    }

    #[test]
    fn ours_includes_aliases() {
        let alias = |p: &str| p == "snip-rs.screenclip";
        assert!(is_ours(
            Some("gravesnip.screenclip"),
            "gravesnip.screenclip",
            alias
        ));
        assert!(is_ours(
            Some("GRAVESNIP.SCREENCLIP"),
            "gravesnip.screenclip",
            alias
        ));
        assert!(is_ours(
            Some("snip-rs.screenclip"),
            "gravesnip.screenclip",
            alias
        ));
        assert!(!is_ours(
            Some("AppXfeq5vwnakrw6cy02kzhq8ekhhsremh62"),
            "gravesnip.screenclip",
            alias
        ));
        assert!(!is_ours(None, "gravesnip.screenclip", alias));
    }
}
