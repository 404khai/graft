//! Vocabulary for grafts themselves: names and lifecycle states.

use std::fmt;
use std::str::FromStr;

/// Maximum length of a [`GraftName`], in characters.
pub const MAX_GRAFT_NAME_LEN: usize = 40;

/// Error returned when a graft name is not valid.
///
/// The refusal names a valid name derived from what was typed, so a tag
/// such as `release-v0.1.0` is one edit away from a name that works
/// (`release-v0-1-0`) instead of a rule to re-read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct InvalidGraftName {
    /// The rejected name.
    pub name: String,
    /// Why it was rejected.
    pub reason: &'static str,
    /// A valid name derived from [`Self::name`], when one can be made.
    pub suggestion: Option<String>,
}

impl InvalidGraftName {
    /// What follows the reason: how a dot is read, when there was one, and
    /// the valid name to use instead.
    fn advice(&self) -> String {
        let Some(slug) = &self.suggestion else {
            return String::new();
        };
        let dot = if self.name.contains('.') {
            ", and a dot becomes a hyphen"
        } else {
            ""
        };
        format!("{dot}: try {slug:?}")
    }
}

impl fmt::Display for InvalidGraftName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid graft name {:?}: {}{}",
            self.name,
            self.reason,
            self.advice()
        )
    }
}

/// The valid name `s` becomes: lowercase ASCII letters and digits kept, any
/// run of other characters read as one hyphen, no leading or trailing
/// hyphen, at most [`MAX_GRAFT_NAME_LEN`] characters. `None` when nothing
/// is left.
#[must_use]
pub fn slug_of(s: &str) -> Option<String> {
    let mut slug = String::with_capacity(s.len().min(MAX_GRAFT_NAME_LEN));
    for c in s.chars().filter_map(|c| c.to_lowercase().next()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(MAX_GRAFT_NAME_LEN);
    let slug = slug.trim_matches('-');
    (!slug.is_empty()).then(|| slug.to_owned())
}

/// A graft's human-chosen name, unique among the grafts of one Root.
///
/// Names are 1 to 40 characters of lowercase ASCII letters, digits and
/// hyphens. They must start with a letter or digit, so a name is never
/// mistaken for a command-line flag, and must not end with a hyphen. Names
/// become directory names (`mounts/<name>/`), and this charset is safe on
/// every filesystem Graft supports.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct GraftName(String);

impl GraftName {
    /// The name as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for GraftName {
    type Err = InvalidGraftName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = |reason| InvalidGraftName {
            name: s.to_owned(),
            reason,
            suggestion: slug_of(s).filter(|slug| slug != s),
        };
        let allowed = |b: u8| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-');
        match s.as_bytes() {
            [] => Err(err("must not be empty")),
            b if b.len() > MAX_GRAFT_NAME_LEN => Err(err("must be at most 40 characters")),
            b if !b.iter().copied().all(allowed) => Err(err(
                "may only contain lowercase letters, digits and hyphens",
            )),
            [b'-', ..] => Err(err("must start with a letter or digit")),
            [.., b'-'] => Err(err("must not end with a hyphen")),
            _ => Ok(Self(s.to_owned())),
        }
    }
}

impl TryFrom<String> for GraftName {
    type Error = InvalidGraftName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<GraftName> for String {
    fn from(name: GraftName) -> Self {
        name.0
    }
}

impl fmt::Display for GraftName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for GraftName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GraftName({})", self.0)
    }
}

/// Where a graft is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraftState {
    /// Recorded, but not yet mounted.
    Created,
    /// Mounted, with an open delta.
    Live,
    /// Its delta has landed in Root.
    Integrated,
    /// Removed; its references are released. Terminal.
    Pruned,
}

impl GraftState {
    /// Every state, in lifecycle order.
    pub const ALL: [Self; 4] = [Self::Created, Self::Live, Self::Integrated, Self::Pruned];

    /// The persisted, lowercase form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Live => "live",
            Self::Integrated => "integrated",
            Self::Pruned => "pruned",
        }
    }

    /// Whether a graft may move from `self` to `next`. Every move is allowed
    /// except out of [`GraftState::Pruned`] and to the same state.
    /// (Integrate may return a graft to `Live` when its test gate fails.)
    #[must_use]
    pub fn can_become(self, next: Self) -> bool {
        self != Self::Pruned && self != next
    }
}

impl fmt::Display for GraftState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a workspace exists for: an agent's own work, or a read-only view of
/// one revision (ADR 0081).
///
/// A ref graft serves a resolved commit so a second tree can be run beside
/// the first one — to find out whether a failure is pre-existing, or to
/// review a delta against a pristine base. It is mounted read-only and it is
/// not a live graft: it holds no delta, claims nothing and never overlaps
/// another graft in Radar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraftKind {
    /// A workspace an agent works in.
    Graft,
    /// A read-only view of one revision.
    Ref,
}

impl GraftKind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::Graft, Self::Ref];

    /// The persisted, lowercase form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Graft => "graft",
            Self::Ref => "ref",
        }
    }

    /// Whether this is a read-only view of a revision.
    #[must_use]
    pub const fn is_ref(self) -> bool {
        matches!(self, Self::Ref)
    }
}

impl fmt::Display for GraftKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when parsing an unknown [`GraftState`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown graft state {0:?}")]
pub struct UnknownGraftState(pub String);

impl FromStr for GraftState {
    type Err = UnknownGraftState;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|state| state.as_str() == s)
            .ok_or_else(|| UnknownGraftState(s.to_owned()))
    }
}

/// Error returned when parsing an unknown [`GraftKind`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown graft kind {0:?}")]
pub struct UnknownGraftKind(pub String);

impl FromStr for GraftKind {
    type Err = UnknownGraftKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| UnknownGraftKind(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(name: &str) -> &'static str {
        name.parse::<GraftName>().unwrap_err().reason
    }

    fn suggestion(name: &str) -> Option<String> {
        name.parse::<GraftName>().unwrap_err().suggestion
    }

    #[test]
    fn accepts_valid_names() {
        for name in ["a", "auth", "fix-login-2", "0day", &"a".repeat(40)] {
            assert_eq!(name.parse::<GraftName>().unwrap().as_str(), name);
        }
    }

    #[test]
    fn rejects_invalid_names() {
        assert_eq!(reason(""), "must not be empty");
        assert_eq!(reason(&"a".repeat(41)), "must be at most 40 characters");
        for bad in ["Auth", "a_b", "a b", "a.b", "a/b", "..", "é"] {
            assert!(reason(bad).starts_with("may only contain"), "{bad}");
        }
        assert_eq!(reason("-a"), "must start with a letter or digit");
        assert_eq!(reason("a-"), "must not end with a hyphen");
        assert_eq!(reason("-"), "must start with a letter or digit");
    }

    #[test]
    fn a_refusal_names_a_valid_slug_from_what_was_typed() {
        for (typed, slug) in [
            ("release-v0.1.0", "release-v0-1-0"),
            ("Release v0.1.0", "release-v0-1-0"),
            ("feature/login_v2", "feature-login-v2"),
            ("feat//two  spaces", "feat-two-spaces"),
            ("-leading", "leading"),
            ("trailing-", "trailing"),
            ("..", ""),
            ("", ""),
        ] {
            assert_eq!(suggestion(typed).as_deref().unwrap_or(""), slug, "{typed}");
        }
        let too_long = format!("{}-{}", "a".repeat(38), "b".repeat(5));
        assert_eq!(
            suggestion(&too_long).map(|s| s.len()),
            Some(MAX_GRAFT_NAME_LEN)
        );
        if let Some(slug) = suggestion("release-v0.1.0") {
            assert!(slug.parse::<GraftName>().is_ok(), "{slug}");
        }
    }

    #[test]
    fn the_refusal_states_the_rule_and_the_slug() {
        let err = "release-v0.1.0".parse::<GraftName>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid graft name \"release-v0.1.0\": may only contain lowercase letters, digits \
             and hyphens, and a dot becomes a hyphen: try \"release-v0-1-0\""
        );
        let too_long = "a".repeat(41);
        assert!(
            too_long
                .parse::<GraftName>()
                .unwrap_err()
                .to_string()
                .contains(&format!("try {:?}", "a".repeat(40)))
        );
    }

    #[test]
    fn length_limit_counts_bytes_of_ascii_only_names() {
        // Non-ASCII is rejected by the charset rule, so bytes == characters.
        assert!(reason(&"é".repeat(20)).starts_with("may only contain"));
    }

    #[test]
    fn kind_round_trips() {
        for kind in GraftKind::ALL {
            assert_eq!(kind.as_str().parse::<GraftKind>().unwrap(), kind);
        }
        assert_eq!(
            "workspace".parse::<GraftKind>().unwrap_err().to_string(),
            "unknown graft kind \"workspace\""
        );
    }

    #[test]
    fn state_round_trips() {
        for state in GraftState::ALL {
            assert_eq!(state.as_str().parse::<GraftState>().unwrap(), state);
        }
        assert!("deleted".parse::<GraftState>().is_err());
    }

    #[test]
    fn pruned_is_terminal() {
        for next in GraftState::ALL {
            assert!(!GraftState::Pruned.can_become(next));
        }
        assert!(GraftState::Created.can_become(GraftState::Live));
        assert!(GraftState::Integrated.can_become(GraftState::Live));
        assert!(!GraftState::Live.can_become(GraftState::Live));
    }
}
