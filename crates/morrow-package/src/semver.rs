//! Semantic version parsing and requirement matching for manifests, lockfiles
//! and registries.
//!
//! The rules follow Semantic Versioning 2.0 for ordering. Requirements are
//! comma-separated comparators (`>=1.0.0, <2.0.0`). A bare version or a caret
//! requirement allows compatible updates (`^1.2.3`, `1.2.3`, `1.2`); a tilde
//! requirement allows patch updates (`~1.2.3`); `=` is exact; `*` matches any
//! release. Pre-release versions match only when a comparator names the same
//! major.minor.patch with a pre-release tag.

use crate::error::PackageError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl Version {
    pub fn parse(text: &str) -> Result<Version, PackageError> {
        let original = text.trim();
        let trimmed = original.strip_prefix('v').unwrap_or(original);
        let without_build = trimmed.split('+').next().unwrap_or(trimmed);
        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre.to_string())),
            Some(_) => {
                return Err(PackageError::Invalid(format!(
                    "invalid version `{original}`: empty pre-release tag"
                )))
            }
            None => (without_build, None),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(PackageError::Invalid(format!(
                "invalid version `{original}`: expected major.minor.patch"
            )));
        }
        let mut numbers = [0u64; 3];
        for (index, part) in parts.iter().enumerate() {
            if part.is_empty() || !part.chars().all(|character| character.is_ascii_digit()) {
                return Err(PackageError::Invalid(format!(
                    "invalid version `{original}`: `{part}` is not a number"
                )));
            }
            numbers[index] = part.parse::<u64>().map_err(|_| {
                PackageError::Invalid(format!("invalid version `{original}`: number is too large"))
            })?;
        }
        if let Some(pre) = &prerelease {
            if pre.split('.').any(|identifier| identifier.is_empty()) {
                return Err(PackageError::Invalid(format!(
                    "invalid version `{original}`: empty pre-release identifier"
                )));
            }
        }
        Ok(Version {
            major: numbers[0],
            minor: numbers[1],
            patch: numbers[2],
            prerelease,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.prerelease {
            write!(formatter, "-{pre}")?;
        }
        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| {
                compare_prerelease(self.prerelease.as_deref(), other.prerelease.as_deref())
            })
    }
}

fn compare_prerelease(left: Option<&str>, right: Option<&str>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (left, right) {
        (None, None) => Ordering::Equal,
        // A release has higher precedence than any pre-release of the same core.
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => {
            for (a, b) in left.split('.').zip(right.split('.')) {
                let ordering = match (a.parse::<u64>(), b.parse::<u64>()) {
                    (Ok(a), Ok(b)) => a.cmp(&b),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => a.cmp(b),
                };
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            left.split('.').count().cmp(&right.split('.').count())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    Any,
    Exact,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    Caret,
    Tilde,
}

#[derive(Clone, Debug)]
struct Comparator {
    operator: Operator,
    version: Version,
    /// Number of numeric components written by the user (1, 2 or 3).
    precision: usize,
}

impl Comparator {
    fn matches(&self, candidate: &Version) -> bool {
        use std::cmp::Ordering;
        if self.operator == Operator::Any {
            return !candidate.is_prerelease();
        }
        // Pre-release candidates only match a comparator that names the same
        // core with a pre-release tag.
        if candidate.is_prerelease()
            && !(self.version.is_prerelease()
                && self.version.major == candidate.major
                && self.version.minor == candidate.minor
                && self.version.patch == candidate.patch)
        {
            return false;
        }
        let ordering = candidate.cmp(&self.version);
        match self.operator {
            Operator::Any => true,
            Operator::Exact => ordering == Ordering::Equal,
            Operator::Greater => ordering == Ordering::Greater,
            Operator::GreaterEqual => ordering != Ordering::Less,
            Operator::Less => ordering == Ordering::Less,
            Operator::LessEqual => ordering != Ordering::Greater,
            Operator::Caret => {
                if ordering == Ordering::Less {
                    return false;
                }
                let upper_ok = if self.version.major > 0 {
                    candidate.major == self.version.major
                } else if self.version.minor > 0 || self.precision >= 2 {
                    candidate.major == 0 && candidate.minor == self.version.minor
                } else {
                    // `^0` allows 0.x releases.
                    candidate.major == 0
                };
                // `^0.0.x` stays on the same patch line.
                if self.version.major == 0
                    && self.version.minor == 0
                    && (self.precision >= 3 || self.version.patch > 0)
                {
                    candidate.major == 0
                        && candidate.minor == 0
                        && candidate.patch == self.version.patch
                } else {
                    upper_ok
                }
            }
            Operator::Tilde => {
                if ordering == Ordering::Less {
                    return false;
                }
                if self.precision <= 1 {
                    candidate.major == self.version.major
                } else {
                    candidate.major == self.version.major && candidate.minor == self.version.minor
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct VersionReq {
    pub raw: String,
    comparators: Vec<Comparator>,
}

impl VersionReq {
    pub fn parse(text: &str) -> Result<VersionReq, PackageError> {
        let raw = text.trim().to_string();
        if raw.is_empty() || raw == "*" {
            return Ok(VersionReq {
                raw,
                comparators: vec![Comparator {
                    operator: Operator::Any,
                    version: Version {
                        major: 0,
                        minor: 0,
                        patch: 0,
                        prerelease: None,
                    },
                    precision: 0,
                }],
            });
        }
        let mut comparators = Vec::new();
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() {
                return Err(PackageError::Invalid(format!(
                    "invalid version requirement `{text}`: empty comparator"
                )));
            }
            comparators.push(parse_comparator(part, &raw)?);
        }
        Ok(VersionReq { raw, comparators })
    }

    pub fn matches_str(&self, version: &str) -> bool {
        match Version::parse(version) {
            Ok(version) => self.matches(&version),
            Err(_) => false,
        }
    }

    pub fn matches(&self, candidate: &Version) -> bool {
        self.comparators
            .iter()
            .all(|comparator| comparator.matches(candidate))
    }
}

fn parse_comparator(part: &str, raw: &str) -> Result<Comparator, PackageError> {
    let (operator, body) = if let Some(rest) = part.strip_prefix(">=") {
        (Operator::GreaterEqual, rest)
    } else if let Some(rest) = part.strip_prefix("<=") {
        (Operator::LessEqual, rest)
    } else if let Some(rest) = part.strip_prefix('>') {
        (Operator::Greater, rest)
    } else if let Some(rest) = part.strip_prefix('<') {
        (Operator::Less, rest)
    } else if let Some(rest) = part.strip_prefix('=') {
        (Operator::Exact, rest)
    } else if let Some(rest) = part.strip_prefix('^') {
        (Operator::Caret, rest)
    } else if let Some(rest) = part.strip_prefix('~') {
        (Operator::Tilde, rest)
    } else {
        (Operator::Caret, part)
    };
    let body = body.trim();
    if body.is_empty() {
        return Err(PackageError::Invalid(format!(
            "invalid version requirement `{raw}`: missing version"
        )));
    }
    let core = body
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()
        .unwrap_or(body);
    let precision = core.split('.').count().min(3);
    let version = Version::parse(body)?;
    Ok(Comparator {
        operator,
        version,
        precision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_order_by_semver_precedence() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.2.0",
            "2.0.0",
        ];
        for pair in ordered.windows(2) {
            let left = Version::parse(pair[0]).unwrap();
            let right = Version::parse(pair[1]).unwrap();
            assert!(left < right, "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(
            Version::parse("v1.2.3+build.5").unwrap().to_string(),
            "1.2.3"
        );
        assert!(Version::parse("1.2.x").is_err());
        assert!(Version::parse("1.2.3-").is_err());
    }

    #[test]
    fn requirements_follow_caret_tilde_and_wildcard_rules() {
        let matches = |requirement: &str, version: &str| {
            VersionReq::parse(requirement).unwrap().matches_str(version)
        };
        assert!(matches("^1.2.3", "1.2.3"));
        assert!(matches("^1.2.3", "1.9.0"));
        assert!(!matches("^1.2.3", "2.0.0"));
        assert!(!matches("^1.2.3", "1.2.2"));
        assert!(matches("1.2.3", "1.9.0"));
        assert!(matches("^0.2.1", "0.2.9"));
        assert!(!matches("^0.2.1", "0.3.0"));
        assert!(!matches("^0.0.3", "0.0.4"));
        assert!(matches("~1.2.3", "1.2.9"));
        assert!(!matches("~1.2.3", "1.3.0"));
        assert!(matches("=1.2.3", "1.2.3"));
        assert!(!matches("=1.2.3", "1.2.4"));
        assert!(matches(">=1.0.0, <2.0.0", "1.5.0"));
        assert!(!matches(">=1.0.0, <2.0.0", "2.0.0"));
        assert!(matches("*", "9.9.9"));
        assert!(!matches("*", "1.0.0-alpha"));
        assert!(matches(">=1.0.0-alpha", "1.0.0-beta"));
        assert!(!matches("^1.0.0", "1.1.0-alpha"));
    }
}
