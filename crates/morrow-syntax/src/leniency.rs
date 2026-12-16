//! Leniency profiles and the resolved settings they produce.
//!
//! Leniency is a lexical, attribute-driven policy. Project configuration sets
//! the base default, file attributes override it, and declaration, block and
//! statement attributes override the inherited value for their own scope.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LeniencyProfile {
    #[default]
    Strict,
    Slight,
    Lenient,
    Dynamic,
    FaultTolerant,
}

impl LeniencyProfile {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "strict" => Some(LeniencyProfile::Strict),
            "slight" => Some(LeniencyProfile::Slight),
            "lenient" => Some(LeniencyProfile::Lenient),
            "dynamic" => Some(LeniencyProfile::Dynamic),
            "fault-tolerant" => Some(LeniencyProfile::FaultTolerant),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LeniencyProfile::Strict => "strict",
            LeniencyProfile::Slight => "slight",
            LeniencyProfile::Lenient => "lenient",
            LeniencyProfile::Dynamic => "dynamic",
            LeniencyProfile::FaultTolerant => "fault-tolerant",
        }
    }

    /// Whether this profile permits any implicit value conversion by default.
    pub fn default_implicit_casts(self) -> bool {
        !matches!(self, LeniencyProfile::Strict)
    }

    /// Whether this profile enables the extended safe conversions
    /// (`Char -> Text` and `T -> Option<T>`).
    pub fn has_extended_casts(self) -> bool {
        matches!(
            self,
            LeniencyProfile::Lenient | LeniencyProfile::Dynamic | LeniencyProfile::FaultTolerant
        )
    }

    /// Whether this profile turns JSON dynamic conversions on by default.
    pub fn default_dynamic_values(self) -> bool {
        matches!(self, LeniencyProfile::Dynamic)
    }

    /// Whether this profile turns error-isolation boundaries on by default.
    pub fn default_recoverable_errors(self) -> RecoverableErrors {
        if matches!(self, LeniencyProfile::FaultTolerant) {
            RecoverableErrors::Isolated
        } else {
            RecoverableErrors::Explicit
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecoverableErrors {
    #[default]
    Explicit,
    Isolated,
}

impl RecoverableErrors {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "explicit" => Some(RecoverableErrors::Explicit),
            "isolated" => Some(RecoverableErrors::Isolated),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RecoverableErrors::Explicit => "explicit",
            RecoverableErrors::Isolated => "isolated",
        }
    }
}

/// A profile plus any explicit rule overrides. `None` means "use the profile's
/// default", so a profile attribute resets earlier rule overrides.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LeniencyConfig {
    pub profile: LeniencyProfile,
    pub implicit_casts: Option<bool>,
    pub dynamic_values: Option<bool>,
    pub recoverable_errors: Option<RecoverableErrors>,
}

impl LeniencyConfig {
    pub fn new(profile: LeniencyProfile) -> Self {
        LeniencyConfig {
            profile,
            ..LeniencyConfig::default()
        }
    }

    pub fn set_profile(&mut self, profile: LeniencyProfile) {
        self.profile = profile;
        self.implicit_casts = None;
        self.dynamic_values = None;
        self.recoverable_errors = None;
    }

    pub fn implicit_casts_enabled(&self) -> bool {
        self.implicit_casts
            .unwrap_or_else(|| self.profile.default_implicit_casts())
    }

    pub fn extended_casts_enabled(&self) -> bool {
        self.implicit_casts_enabled() && self.profile.has_extended_casts()
    }

    pub fn dynamic_values_enabled(&self) -> bool {
        self.dynamic_values
            .unwrap_or_else(|| self.profile.default_dynamic_values())
    }

    pub fn recoverable_errors_policy(&self) -> RecoverableErrors {
        self.recoverable_errors
            .unwrap_or_else(|| self.profile.default_recoverable_errors())
    }

    /// Whether this effective configuration is exactly the strict default.
    pub fn is_strict(&self) -> bool {
        self.profile == LeniencyProfile::Strict
            && !self.implicit_casts_enabled()
            && !self.dynamic_values_enabled()
            && self.recoverable_errors_policy() == RecoverableErrors::Explicit
    }

    /// Recognize and apply one leniency attribute. Returns `None` when the
    /// attribute is not part of the leniency family.
    pub fn apply_attribute(&mut self, name: &str, args: &[String]) -> Option<Result<(), String>> {
        match name {
            "leniency" => Some(self.apply_profile(args)),
            "implicit_casts" => Some(self.apply_bool_rule(name, args, |config, value| {
                config.implicit_casts = Some(value);
            })),
            "dynamic_values" => Some(self.apply_bool_rule(name, args, |config, value| {
                config.dynamic_values = Some(value);
            })),
            "recoverable_errors" => Some(self.apply_recoverable(args)),
            _ => None,
        }
    }

    fn apply_profile(&mut self, args: &[String]) -> Result<(), String> {
        if args.len() != 1 {
            return Err("`@leniency` needs one profile argument".into());
        }
        let Some(profile) = LeniencyProfile::parse(&args[0]) else {
            return Err(format!(
                "unknown leniency profile `{}`; use strict, slight, lenient, dynamic or fault-tolerant",
                args[0]
            ));
        };
        self.set_profile(profile);
        Ok(())
    }

    fn apply_bool_rule(
        &mut self,
        name: &str,
        args: &[String],
        set: impl FnOnce(&mut Self, bool),
    ) -> Result<(), String> {
        if args.len() != 1 || !matches!(args[0].as_str(), "true" | "false") {
            return Err(format!(
                "`@{name}` needs one boolean argument: true or false"
            ));
        }
        set(self, args[0] == "true");
        Ok(())
    }

    fn apply_recoverable(&mut self, args: &[String]) -> Result<(), String> {
        if args.len() != 1 {
            return Err("`@recoverable_errors` needs one policy argument".into());
        }
        let Some(policy) = RecoverableErrors::parse(&args[0]) else {
            return Err(format!(
                "unknown recoverable_errors policy `{}`; use explicit or isolated",
                args[0]
            ));
        };
        self.recoverable_errors = Some(policy);
        Ok(())
    }
}

pub fn is_leniency_attribute(name: &str) -> bool {
    matches!(
        name,
        "leniency" | "implicit_casts" | "dynamic_values" | "recoverable_errors"
    )
}
