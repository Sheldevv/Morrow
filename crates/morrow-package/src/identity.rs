//! Canonical package identities and official namespace shorthand resolution.
//!
//! A package is either an unqualified legacy name (`raylib`) or a publisher
//! qualified name (`@morrowlang/raylib`). Resolution of an unqualified request
//! is centralized here so every CLI command and registry backend applies the
//! same rules: explicit qualified names are never rewritten, shorthand selects
//! a unique official package, and ambiguous shorthand is an error.

use std::fmt;

/// Namespaces owned by the Morrow project. Unqualified requests are checked
/// against these namespaces before legacy unqualified packages.
pub const OFFICIAL_NAMESPACES: [&str; 2] = ["@morrow", "@morrowlang"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageIdError {
    pub input: String,
    pub message: String,
}

impl fmt::Display for PackageIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for PackageIdError {}

impl PackageIdError {
    fn new(input: &str, message: impl Into<String>) -> Self {
        PackageIdError {
            input: input.to_string(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageId {
    publisher: Option<String>,
    name: String,
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
}

impl PackageId {
    /// Parse an unqualified legacy name or a qualified `@publisher/name`.
    /// The input is kept exactly as written within each valid segment.
    pub fn parse(input: &str) -> Result<Self, PackageIdError> {
        if input.is_empty() || input.len() > 128 {
            return Err(PackageIdError::new(
                input,
                "package name must be 1 to 128 characters",
            ));
        }
        if let Some(rest) = input.strip_prefix('@') {
            let mut parts = rest.split('/');
            let publisher = parts.next().unwrap_or_default();
            let name = parts.next().unwrap_or_default();
            if parts.next().is_some() || !valid_segment(publisher) || !valid_segment(name) {
                return Err(PackageIdError::new(
                    input,
                    format!("package name `{input}` is not a valid `@publisher/name` identifier"),
                ));
            }
            Ok(PackageId {
                publisher: Some(publisher.to_string()),
                name: name.to_string(),
            })
        } else {
            if !valid_segment(input) {
                return Err(PackageIdError::new(
                    input,
                    format!(
                        "package name `{input}` may contain only letters, digits, `-`, `_` and `.`"
                    ),
                ));
            }
            Ok(PackageId {
                publisher: None,
                name: input.to_string(),
            })
        }
    }

    pub fn unqualified(name: &str) -> Result<Self, PackageIdError> {
        if name.starts_with('@') || name.contains('/') {
            return Err(PackageIdError::new(
                name,
                format!("`{name}` is not an unqualified package name"),
            ));
        }
        Self::parse(name)
    }

    pub fn is_qualified(&self) -> bool {
        self.publisher.is_some()
    }

    pub fn publisher(&self) -> Option<&str> {
        self.publisher.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The canonical storage and display form: `@publisher/name`, or the plain
    /// legacy name when there is no publisher.
    pub fn canonical(&self) -> String {
        match &self.publisher {
            Some(publisher) => format!("@{publisher}/{}", self.name),
            None => self.name.clone(),
        }
    }

    /// A deterministic, filesystem-safe filename stem for this identity.
    /// Legacy names are unchanged; `@` and `/` in qualified identities are
    /// percent-encoded. `%` cannot appear in a legacy package name, so the two
    /// forms cannot collide.
    pub fn cache_stem(&self) -> String {
        let canonical = self.canonical();
        let mut output = String::with_capacity(canonical.len());
        for byte in canonical.as_bytes() {
            if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.') {
                output.push(*byte as char);
            } else {
                output.push_str(&format!("%{byte:02X}"));
            }
        }
        output
    }

    /// Both official namespace candidates for an unqualified name, in the fixed
    /// order used for ambiguity reporting (`@morrow`, then `@morrowlang`).
    pub fn official_candidates(name: &str) -> Result<[PackageId; 2], PackageIdError> {
        let base = Self::unqualified(name)?;
        Ok([
            PackageId {
                publisher: Some("morrow".into()),
                name: base.name.clone(),
            },
            PackageId {
                publisher: Some("morrowlang".into()),
                name: base.name,
            },
        ])
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.canonical())
    }
}

impl std::str::FromStr for PackageId {
    type Err = PackageIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

/// Validate a package name for manifests, archives and registry records.
pub fn validate_package_id(name: &str) -> Result<PackageId, PackageIdError> {
    PackageId::parse(name)
}

/// Filesystem-safe stem for a canonical identity or raw dependency key.
pub fn cache_stem(name: &str) -> String {
    match PackageId::parse(name) {
        Ok(id) => id.cache_stem(),
        Err(_) => {
            let mut output = String::with_capacity(name.len());
            for byte in name.as_bytes() {
                if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.') {
                    output.push(*byte as char);
                } else {
                    output.push_str(&format!("%{byte:02X}"));
                }
            }
            output
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveError {
    Invalid(PackageIdError),
    NotFound {
        requested: String,
        tried: Vec<String>,
    },
    Ambiguous {
        requested: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::Invalid(error) => write!(formatter, "{error}"),
            ResolveError::NotFound { requested, tried } => {
                write!(
                    formatter,
                    "package `{requested}` was not found (tried {})",
                    tried
                        .iter()
                        .map(|candidate| format!("`{candidate}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            ResolveError::Ambiguous {
                requested,
                candidates,
            } => write!(
                formatter,
                "package `{requested}` is ambiguous: both {} exist; use a fully qualified name",
                candidates
                    .iter()
                    .map(|candidate| format!("`{candidate}`"))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
        }
    }
}

impl std::error::Error for ResolveError {}

/// Resolve a user-supplied package request to its canonical identity.
///
/// `exists` receives canonical identity strings and reports whether that
/// identity is available in the active catalog.
///
/// Rules, in order:
/// 1. A qualified name is returned unchanged after checking that it exists.
/// 2. An unqualified name that exists in `@morrow` resolves there.
/// 3. An unqualified name that exists in `@morrowlang` resolves there.
/// 4. If both official namespaces contain the name, resolution fails with
///    `ResolveError::Ambiguous` and names both choices.
/// 5. If neither official namespace contains it, a legacy unqualified package
///    with exactly that name resolves to itself.
pub fn resolve_request(
    request: &str,
    mut exists: impl FnMut(&str) -> bool,
) -> Result<PackageId, ResolveError> {
    let id = PackageId::parse(request).map_err(ResolveError::Invalid)?;
    if id.is_qualified() {
        let canonical = id.canonical();
        if exists(&canonical) {
            return Ok(id);
        }
        return Err(ResolveError::NotFound {
            requested: request.to_string(),
            tried: vec![canonical],
        });
    }
    let candidates = PackageId::official_candidates(id.name()).map_err(ResolveError::Invalid)?;
    let mut present = Vec::new();
    for candidate in &candidates {
        if exists(&candidate.canonical()) {
            present.push(candidate.clone());
        }
    }
    match present.len() {
        1 => Ok(present.remove(0)),
        0 => {
            let legacy = id.canonical();
            if exists(&legacy) {
                Ok(id)
            } else {
                let mut tried = candidates
                    .iter()
                    .map(PackageId::canonical)
                    .collect::<Vec<_>>();
                tried.push(legacy);
                Err(ResolveError::NotFound {
                    requested: request.to_string(),
                    tried,
                })
            }
        }
        _ => Err(ResolveError::Ambiguous {
            requested: request.to_string(),
            candidates: present.iter().map(PackageId::canonical).collect(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn catalog(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn parses_legacy_and_qualified_identities() {
        let legacy = PackageId::parse("raylib").unwrap();
        assert!(!legacy.is_qualified());
        assert_eq!(legacy.canonical(), "raylib");
        assert_eq!(legacy.name(), "raylib");
        assert_eq!(legacy.publisher(), None);

        let qualified = PackageId::parse("@morrowlang/raylib").unwrap();
        assert!(qualified.is_qualified());
        assert_eq!(qualified.publisher(), Some("morrowlang"));
        assert_eq!(qualified.name(), "raylib");
        assert_eq!(qualified.canonical(), "@morrowlang/raylib");
        assert_eq!(qualified.to_string(), "@morrowlang/raylib");
    }

    #[test]
    fn rejects_malformed_identities() {
        for bad in [
            "",
            "@",
            "@/raylib",
            "@morrow/",
            "@morrow/ray lib",
            "@morrow/a/b",
            "raylib@1.0",
            "raylib/gui",
            "@morrow/..",
            &"a".repeat(129),
        ] {
            assert!(PackageId::parse(bad).is_err(), "should reject `{bad}`");
        }
    }

    #[test]
    fn cache_stems_are_safe_and_collision_free() {
        assert_eq!(PackageId::parse("raylib").unwrap().cache_stem(), "raylib");
        assert_eq!(
            PackageId::parse("@morrowlang/raylib").unwrap().cache_stem(),
            "%40morrowlang%2Fraylib"
        );
        assert_ne!(
            PackageId::parse("@morrow/gui").unwrap().cache_stem(),
            PackageId::parse("morrow_gui").unwrap().cache_stem()
        );
    }

    #[test]
    fn shorthand_prefers_the_unique_official_namespace() {
        let available = catalog(&["@morrowlang/raylib", "@morrow/gui"]);
        assert_eq!(
            resolve_request("raylib", |id| available.contains(id))
                .unwrap()
                .canonical(),
            "@morrowlang/raylib"
        );
        assert_eq!(
            resolve_request("gui", |id| available.contains(id))
                .unwrap()
                .canonical(),
            "@morrow/gui"
        );
    }

    #[test]
    fn both_official_namespaces_are_an_ambiguity_error() {
        let available = catalog(&["@morrow/gui", "@morrowlang/gui"]);
        let error = resolve_request("gui", |id| available.contains(id)).unwrap_err();
        match error {
            ResolveError::Ambiguous { candidates, .. } => {
                assert_eq!(candidates, vec!["@morrow/gui", "@morrowlang/gui"]);
            }
            other => panic!("unexpected error: {other}"),
        }
        // An explicit qualified request is never rewritten or ambiguous.
        assert_eq!(
            resolve_request("@morrowlang/gui", |id| available.contains(id))
                .unwrap()
                .canonical(),
            "@morrowlang/gui"
        );
    }

    #[test]
    fn legacy_names_resolve_only_when_no_official_package_exists() {
        let available = catalog(&["geometry", "thirdparty/not-qualified"]);
        assert_eq!(
            resolve_request("geometry", |id| available.contains(id))
                .unwrap()
                .canonical(),
            "geometry"
        );
        // The third entry is not a valid qualified name and must not match
        // the unqualified request either.
        assert!(resolve_request("not-qualified", |id| available.contains(id)).is_err());
        let reserved = catalog(&["@morrow/raylib", "raylib"]);
        assert_eq!(
            resolve_request("raylib", |id| reserved.contains(id))
                .unwrap()
                .canonical(),
            "@morrow/raylib"
        );
    }

    #[test]
    fn explicit_qualified_names_are_not_rewritten() {
        let available = catalog(&["@morrowlang/raylib", "@acme/tool"]);
        assert_eq!(
            resolve_request("@acme/tool", |id| available.contains(id))
                .unwrap()
                .canonical(),
            "@acme/tool"
        );
        assert!(matches!(
            resolve_request("@other/tool", |id| available.contains(id)),
            Err(ResolveError::NotFound { .. })
        ));
    }
}
