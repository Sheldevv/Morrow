//! Morrow bytecode: the portable, versioned program image.
//!
//! The image is produced after parsing and type checking, so a virtual machine
//! never re-parses source and never repeats name resolution. It holds the
//! checked program, the expression type table, the display name, and any
//! embedded assets.
//!
//! Format (`MBC1`):
//!
//! ```text
//! offset  size  field
//! 0       8     magic "MORROWBC"
//! 8       2     major version (little endian)
//! 10      2     minor version (little endian)
//! 12      4     flags (bit 0: assets present)
//! 16      8     FNV-1a checksum of the payload
//! 24      8     payload length
//! 32      n     payload (bincode-encoded `Module`)
//! ```
//!
//! The major version must match the VM exactly. A newer minor version is
//! rejected: the VM does not guess what a future instruction means. Every image
//! is validated before execution, so a corrupt or truncated file is a clean
//! error, never a panic.
//!
//! The current image is a *structured* bytecode: one typed instruction tree per
//! function rather than fixed-width stack ops. It keeps the reference evaluator
//! and every backend on one semantics. A fixed-width lowering is future work;
//! see `spec/09-compiler.md` and `ARCHITECTURE.md`.

use std::collections::{BTreeMap, HashMap};

use bincode::Options;
use morrow_semantics::Ty;
use morrow_syntax::{ItemKind, Program};
use serde::{Deserialize, Serialize};

pub const MAGIC: [u8; 8] = *b"MORROWBC";
pub const FORMAT_MAJOR: u16 = 1;
pub const FORMAT_MINOR: u16 = 6;
pub const HEADER_LEN: usize = 32;

/// Largest image the loader accepts. This is a safety limit, not a language
/// rule; a 256 MiB program is far beyond anything the reference toolchain
/// builds.
pub const MAX_PAYLOAD: usize = 256 * 1024 * 1024;
pub const MAX_ASSETS: usize = 4096;
pub const MAX_ASSET_NAME: usize = 1024;
pub const MAX_ASSET_SIZE: usize = 64 * 1024 * 1024;

/// One embedded application resource, addressed by a relative name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// One imported library module embedded in an image.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BytecodeModule {
    pub names: Vec<String>,
    pub program: Program,
    pub types: BTreeMap<u64, Ty>,
    pub conversions: BTreeMap<(u64, u64), Ty>,
}

impl BytecodeModule {
    pub fn new(
        names: Vec<String>,
        program: Program,
        types: HashMap<usize, Ty>,
        conversions: HashMap<(usize, usize), Ty>,
    ) -> BytecodeModule {
        BytecodeModule {
            names,
            program,
            types: types
                .into_iter()
                .map(|(offset, ty)| (offset as u64, ty))
                .collect(),
            conversions: conversions
                .into_iter()
                .map(|((start, end), ty)| ((start as u64, end as u64), ty))
                .collect(),
        }
    }
}

/// A checked Morrow program, ready for execution or distribution.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Module {
    pub format_major: u16,
    pub format_minor: u16,
    pub source_name: String,
    pub source_len: u64,
    pub program: Program,
    pub types: BTreeMap<u64, Ty>,
    pub conversions: BTreeMap<(u64, u64), Ty>,
    pub assets: Vec<Asset>,
    /// Imported library modules (`use`), available at run time.
    pub modules: Vec<BytecodeModule>,
}

/// Format 1.0 image body, without embedded library modules.
#[derive(Deserialize)]
struct ModuleV0 {
    format_major: u16,
    format_minor: u16,
    source_name: String,
    source_len: u64,
    program: Program,
    types: BTreeMap<u64, Ty>,
    conversions: BTreeMap<(u64, u64), Ty>,
    assets: Vec<Asset>,
}

impl Module {
    pub fn new(
        source_name: impl Into<String>,
        source_len: usize,
        program: Program,
        types: HashMap<usize, Ty>,
        conversions: HashMap<(usize, usize), Ty>,
        assets: Vec<Asset>,
    ) -> Module {
        Module {
            format_major: FORMAT_MAJOR,
            format_minor: FORMAT_MINOR,
            source_name: source_name.into(),
            source_len: source_len as u64,
            program,
            // A sorted map makes the encoding deterministic: hash-map
            // iteration order must never reach the image bytes.
            types: types
                .into_iter()
                .map(|(offset, ty)| (offset as u64, ty))
                .collect(),
            conversions: conversions
                .into_iter()
                .map(|((start, end), ty)| ((start as u64, end as u64), ty))
                .collect(),
            assets,
            modules: Vec::new(),
        }
    }

    /// Attach imported library modules to this image.
    pub fn with_modules(mut self, modules: Vec<BytecodeModule>) -> Module {
        self.modules = modules;
        self
    }

    /// Structural checks that do not need the source text.
    pub fn validate(&self) -> Result<(), BytecodeError> {
        if self.format_major != FORMAT_MAJOR {
            return Err(BytecodeError::UnsupportedVersion {
                found_major: self.format_major,
                found_minor: self.format_minor,
            });
        }
        if self.format_minor > FORMAT_MINOR {
            return Err(BytecodeError::UnsupportedVersion {
                found_major: self.format_major,
                found_minor: self.format_minor,
            });
        }
        if self.assets.len() > MAX_ASSETS {
            return Err(BytecodeError::Invalid(format!(
                "{} embedded assets exceed the limit of {MAX_ASSETS}",
                self.assets.len()
            )));
        }
        let mut seen = std::collections::BTreeSet::new();
        for asset in &self.assets {
            validate_asset_name(&asset.name)?;
            if asset.bytes.len() > MAX_ASSET_SIZE {
                return Err(BytecodeError::Invalid(format!(
                    "asset `{}` is larger than {MAX_ASSET_SIZE} bytes",
                    asset.name
                )));
            }
            if !seen.insert(asset.name.as_str()) {
                return Err(BytecodeError::Invalid(format!(
                    "duplicate embedded asset `{}`",
                    asset.name
                )));
            }
        }
        if let Some((offset, _)) = self.types.iter().next_back() {
            if *offset > self.source_len {
                return Err(BytecodeError::Invalid(format!(
                    "the expression type table points past the end of the source ({offset} > {})",
                    self.source_len
                )));
            }
        }
        let mut functions = std::collections::BTreeSet::new();
        for item in &self.program.items {
            if let ItemKind::Function(function) = &item.kind {
                if !functions.insert(function.name.as_str()) {
                    return Err(BytecodeError::Invalid(format!(
                        "duplicate top-level function `{}`",
                        function.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// The entry point, if this module has one. A module with only tests is a
    /// valid image; running it reports the missing `main` like the interpreter.
    pub fn main_function(&self) -> Option<&morrow_syntax::FnDecl> {
        self.program.items.iter().find_map(|item| match &item.kind {
            ItemKind::Function(function) if function.name == "main" => Some(function),
            _ => None,
        })
    }
}

fn validate_asset_name(name: &str) -> Result<(), BytecodeError> {
    if name.is_empty() {
        return Err(BytecodeError::Invalid(
            "an embedded asset needs a name".into(),
        ));
    }
    if name.len() > MAX_ASSET_NAME {
        return Err(BytecodeError::Invalid(format!(
            "asset name is longer than {MAX_ASSET_NAME} bytes"
        )));
    }
    if name.starts_with('/') || name.starts_with('\\') {
        return Err(BytecodeError::Invalid(format!(
            "asset `{name}` must be relative"
        )));
    }
    for part in name.split(['/', '\\']) {
        if part == ".." || part.is_empty() {
            return Err(BytecodeError::Invalid(format!(
                "asset `{name}` must not contain `..` or empty segments"
            )));
        }
    }
    if name.contains('\0') {
        return Err(BytecodeError::Invalid(
            "an asset name must not contain a NUL byte".into(),
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BytecodeError {
    Truncated { needed: usize, found: usize },
    BadMagic,
    UnsupportedVersion { found_major: u16, found_minor: u16 },
    ChecksumMismatch { expected: u64, found: u64 },
    PayloadTooLarge { size: usize, limit: usize },
    Decode(String),
    Invalid(String),
}

impl std::fmt::Display for BytecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BytecodeError::Truncated { needed, found } => write!(
                f,
                "the image is truncated: {found} bytes, at least {needed} needed"
            ),
            BytecodeError::BadMagic => write!(f, "this is not a Morrow bytecode image"),
            BytecodeError::UnsupportedVersion {
                found_major,
                found_minor,
            } => write!(
                f,
                "bytecode format {found_major}.{found_minor} is not supported; this VM runs {FORMAT_MAJOR}.{FORMAT_MINOR}"
            ),
            BytecodeError::ChecksumMismatch { expected, found } => write!(
                f,
                "the image checksum does not match (expected {expected:016x}, found {found:016x}); the file is corrupt"
            ),
            BytecodeError::PayloadTooLarge { size, limit } => write!(
                f,
                "the image payload is {size} bytes, above the {limit}-byte limit"
            ),
            BytecodeError::Decode(message) => write!(f, "cannot decode the image: {message}"),
            BytecodeError::Invalid(message) => write!(f, "invalid image: {message}"),
        }
    }
}

impl std::error::Error for BytecodeError {}

/// FNV-1a, 64 bit. Chosen because it needs no dependency and catches truncation
/// and bit flips, which is what an integrity check for a local build must do.
pub fn checksum(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn encode(module: &Module) -> Result<Vec<u8>, BytecodeError> {
    module.validate()?;
    let payload = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_PAYLOAD as u64)
        .serialize(module)
        .map_err(|error| BytecodeError::Decode(format!("cannot encode: {error}")))?;
    if payload.len() > MAX_PAYLOAD {
        return Err(BytecodeError::PayloadTooLarge {
            size: payload.len(),
            limit: MAX_PAYLOAD,
        });
    }
    let flags: u32 = if module.assets.is_empty() { 0 } else { 1 };
    let mut image = Vec::with_capacity(HEADER_LEN + payload.len());
    image.extend_from_slice(&MAGIC);
    image.extend_from_slice(&FORMAT_MAJOR.to_le_bytes());
    image.extend_from_slice(&FORMAT_MINOR.to_le_bytes());
    image.extend_from_slice(&flags.to_le_bytes());
    image.extend_from_slice(&checksum(&payload).to_le_bytes());
    image.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    image.extend_from_slice(&payload);
    Ok(image)
}

pub fn decode(image: &[u8]) -> Result<Module, BytecodeError> {
    if image.len() < MAGIC.len() {
        return Err(BytecodeError::Truncated {
            needed: HEADER_LEN,
            found: image.len(),
        });
    }
    if image[..MAGIC.len()] != MAGIC {
        return Err(BytecodeError::BadMagic);
    }
    if image.len() < HEADER_LEN {
        return Err(BytecodeError::Truncated {
            needed: HEADER_LEN,
            found: image.len(),
        });
    }
    let major = u16::from_le_bytes([image[8], image[9]]);
    let minor = u16::from_le_bytes([image[10], image[11]]);
    if major != FORMAT_MAJOR || minor > FORMAT_MINOR {
        return Err(BytecodeError::UnsupportedVersion {
            found_major: major,
            found_minor: minor,
        });
    }
    let expected = u64::from_le_bytes(image[16..24].try_into().unwrap_or_default());
    let length = u64::from_le_bytes(image[24..32].try_into().unwrap_or_default()) as usize;
    if length > MAX_PAYLOAD {
        return Err(BytecodeError::PayloadTooLarge {
            size: length,
            limit: MAX_PAYLOAD,
        });
    }
    let end = HEADER_LEN
        .checked_add(length)
        .ok_or(BytecodeError::Truncated {
            needed: usize::MAX,
            found: image.len(),
        })?;
    if image.len() < end {
        return Err(BytecodeError::Truncated {
            needed: end,
            found: image.len(),
        });
    }
    let payload = &image[HEADER_LEN..end];
    let found = checksum(payload);
    if found != expected {
        return Err(BytecodeError::ChecksumMismatch { expected, found });
    }
    let module: Module = if minor == 0 {
        let old: ModuleV0 = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(MAX_PAYLOAD as u64)
            .deserialize(payload)
            .map_err(|error| BytecodeError::Decode(error.to_string()))?;
        Module {
            format_major: old.format_major,
            format_minor: old.format_minor,
            source_name: old.source_name,
            source_len: old.source_len,
            program: old.program,
            types: old.types,
            conversions: old.conversions,
            assets: old.assets,
            modules: Vec::new(),
        }
    } else {
        bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(MAX_PAYLOAD as u64)
            .deserialize(payload)
            .map_err(|error| BytecodeError::Decode(error.to_string()))?
    };
    module.validate()?;
    Ok(module)
}

// ---------------------------------------------------------------------------
// Fused executable container
// ---------------------------------------------------------------------------

/// 16-byte marker at the end of a fused executable. The image is a normal
/// native executable with a bytecode payload appended, in the style of a
/// self-extracting archive. The host OS ignores trailing bytes in ELF, PE and
/// Mach-O files, so the executable still runs.
pub const FUSED_MAGIC: [u8; 16] = *b"MORROW-FUSED-1\0\0";
pub const FUSED_FOOTER_LEN: usize = 16 + 8 + 8 + 8;

/// Appends a payload and a footer to an executable image.
pub fn fuse(vm_image: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut image = Vec::with_capacity(vm_image.len() + payload.len() + FUSED_FOOTER_LEN);
    image.extend_from_slice(vm_image);
    image.extend_from_slice(payload);
    image.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    image.extend_from_slice(&checksum(payload).to_le_bytes());
    image.extend_from_slice(&(vm_image.len() as u64).to_le_bytes());
    image.extend_from_slice(&FUSED_MAGIC);
    image
}

/// Returns the embedded payload of a fused executable, if the footer is
/// present and its checksum matches.
pub fn embedded_payload(image: &[u8]) -> Option<&[u8]> {
    if image.len() < FUSED_FOOTER_LEN {
        return None;
    }
    let footer = &image[image.len() - FUSED_FOOTER_LEN..];
    if footer[24..40] != FUSED_MAGIC {
        return None;
    }
    let length = u64::from_le_bytes(footer[0..8].try_into().ok()?) as usize;
    let expected = u64::from_le_bytes(footer[8..16].try_into().ok()?);
    let base = u64::from_le_bytes(footer[16..24].try_into().ok()?) as usize;
    if base > image.len() || length > image.len() - base {
        return None;
    }
    // The payload sits directly before the footer.
    let end = image.len() - FUSED_FOOTER_LEN;
    if length > end {
        return None;
    }
    let start = end - length;
    if start != base {
        return None;
    }
    let payload = &image[start..end];
    if checksum(payload) != expected {
        return None;
    }
    Some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_syntax::parse_program;

    fn module() -> Module {
        let source = "fn main() {\n    print(\"hi\")\n}\n";
        let parsed = parse_program(source);
        Module::new(
            "demo.morrow",
            source.len(),
            parsed.program,
            HashMap::new(),
            HashMap::new(),
            Vec::new(),
        )
    }

    #[test]
    fn image_round_trips_and_checks_its_payload() {
        let module = module();
        let image = encode(&module).expect("encode");
        let decoded = decode(&image).expect("decode");
        assert_eq!(decoded.format_major, FORMAT_MAJOR);
        assert!(decoded.main_function().is_some());
        assert_eq!(decoded.source_name, "demo.morrow");
    }

    #[test]
    fn corrupt_images_are_rejected_without_panicking() {
        let image = encode(&module()).expect("encode");
        let mut damaged = image.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 0xff;
        assert!(matches!(
            decode(&damaged),
            Err(BytecodeError::ChecksumMismatch { .. })
        ));
        assert!(matches!(
            decode(&image[..20]),
            Err(BytecodeError::Truncated { .. })
        ));
        assert!(matches!(
            decode(b"not an image"),
            Err(BytecodeError::BadMagic)
        ));
    }

    #[test]
    fn encoding_is_deterministic() {
        let module = module();
        let first = encode(&module).expect("encode");
        let second = encode(&module).expect("encode");
        assert_eq!(first, second);
    }

    #[test]
    fn unsafe_asset_names_are_rejected() {
        let mut module = module();
        module.assets.push(Asset {
            name: "../secret.txt".into(),
            bytes: vec![1],
        });
        assert!(matches!(module.validate(), Err(BytecodeError::Invalid(_))));
        module.assets[0].name = "assets/secret.txt".into();
        assert!(module.validate().is_ok());
    }

    #[test]
    fn fused_footer_is_detected_and_verified() {
        let image = b"\x7fELF pretend executable";
        let payload = encode(&module()).expect("encode");
        let fused = fuse(image, &payload);
        assert_eq!(embedded_payload(&fused), Some(payload.as_slice()));
        let mut damaged = fused.clone();
        let index = damaged.len() / 2;
        damaged[index] ^= 1;
        assert_eq!(embedded_payload(&damaged), None);
        assert_eq!(embedded_payload(image), None);
    }
}
