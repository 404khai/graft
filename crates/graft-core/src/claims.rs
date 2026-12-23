//! How far one claim reaches (ADR 0018, ADR 0090).

use std::fmt;
use std::str::FromStr;

/// What a claim covers.
///
/// A claim on a directory names every file under it, including files that
/// do not exist yet: that is what `graft plan` already means by a directory
/// in a task, and what an agent means when it claims one. A claim on a file
/// covers that file (or one symbol in it) and nothing else.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum ClaimScope {
    /// That one file, or one symbol in it.
    #[default]
    File,
    /// Every file at or under one directory.
    Prefix,
}

impl ClaimScope {
    /// Every scope.
    pub const ALL: [Self; 2] = [Self::File, Self::Prefix];

    /// The persisted, lowercase form.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Prefix => "prefix",
        }
    }
}

impl fmt::Display for ClaimScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Error returned when parsing an unknown [`ClaimScope`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown claim scope {0:?}")]
pub struct UnknownClaimScope(pub String);

impl FromStr for ClaimScope {
    type Err = UnknownClaimScope;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|scope| scope.as_str() == s)
            .ok_or_else(|| UnknownClaimScope(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_round_trip() {
        for scope in ClaimScope::ALL {
            assert_eq!(scope.as_str().parse::<ClaimScope>().unwrap(), scope);
        }
        assert_eq!(ClaimScope::default(), ClaimScope::File);
        assert_eq!(
            "tree".parse::<ClaimScope>().unwrap_err().to_string(),
            "unknown claim scope \"tree\""
        );
    }
}
