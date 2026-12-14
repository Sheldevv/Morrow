use std::fmt;

#[derive(Debug)]
pub enum PackageError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Toml(toml::de::Error),
    Invalid(String),
    UnsupportedVersion { found_major: u16, found_minor: u16 },
}

impl fmt::Display for PackageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackageError::Io(error) => write!(formatter, "{error}"),
            PackageError::Json(error) => write!(formatter, "invalid JSON: {error}"),
            PackageError::Toml(error) => write!(formatter, "invalid TOML: {error}"),
            PackageError::Invalid(message) => write!(formatter, "{message}"),
            PackageError::UnsupportedVersion {
                found_major,
                found_minor,
            } => write!(
                formatter,
                "package format {found_major}.{found_minor} is not supported (this tool implements 1.0)"
            ),
        }
    }
}

impl std::error::Error for PackageError {}

impl From<std::io::Error> for PackageError {
    fn from(error: std::io::Error) -> Self {
        PackageError::Io(error)
    }
}

impl From<serde_json::Error> for PackageError {
    fn from(error: serde_json::Error) -> Self {
        PackageError::Json(error)
    }
}

impl From<toml::de::Error> for PackageError {
    fn from(error: toml::de::Error) -> Self {
        PackageError::Toml(error)
    }
}
