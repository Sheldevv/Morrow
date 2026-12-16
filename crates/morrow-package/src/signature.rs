//! Detached Ed25519 package signatures and key files.
//!
//! A signature signs the package identity and its SHA-256 hash, never the
//! archive bytes directly, so signing does not change any entry hash. The
//! signature is stored next to the archive (`.mpk.sig.json`) or sent to a
//! registry with the package. The signed message is:
//!
//! ```text
//! morrow-signature-v1
//! <package name>
//! <package version>
//! <sha256 hex of the package bytes>
//! ```

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::container::hex;
use crate::error::PackageError;

pub const SIGNATURE_FORMAT: &str = "morrow-signature-v1";
pub const KEY_FILE_HEADER: &str = "MORROW-SECRET-KEY-V1";

/// A detached signature record. This is also the JSON stored beside a package
/// and the shape a registry returns for a signed version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageSignature {
    pub format: String,
    pub package: String,
    pub version: String,
    pub sha256: String,
    pub public_key: String,
    pub signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_at: Option<String>,
}

impl PackageSignature {
    pub fn to_json_pretty(&self) -> Result<String, PackageError> {
        serde_json::to_string_pretty(self)
            .map(|text| format!("{text}\n"))
            .map_err(|error| PackageError::Invalid(format!("cannot encode signature: {error}")))
    }

    pub fn from_json(text: &str) -> Result<Self, PackageError> {
        serde_json::from_str(text)
            .map_err(|error| PackageError::Invalid(format!("invalid signature file: {error}")))
    }

    /// Check the record fields and verify the signature against the package
    /// name, version and hash.
    pub fn verify(&self) -> Result<(), PackageError> {
        if self.format != SIGNATURE_FORMAT {
            return Err(PackageError::Invalid(format!(
                "unsupported signature format `{}`",
                self.format
            )));
        }
        verify_package_signature(
            &self.public_key,
            &self.package,
            &self.version,
            &self.sha256,
            &self.signature,
        )
    }
}

/// A 32-byte Ed25519 seed. Keep it secret; it is the private key.
pub fn generate_seed() -> Result<[u8; 32], PackageError> {
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed)
        .map_err(|error| PackageError::Invalid(format!("cannot read random bytes: {error}")))?;
    Ok(seed)
}

pub fn public_key_hex(seed: &[u8; 32]) -> String {
    hex(&SigningKey::from_bytes(seed).verifying_key().to_bytes())
}

pub fn sign_package_hash(
    seed: &[u8; 32],
    package: &str,
    version: &str,
    sha256_hex: &str,
    publisher: Option<&str>,
) -> Result<PackageSignature, PackageError> {
    validate_hex(sha256_hex, 32, "sha256")?;
    let signing = SigningKey::from_bytes(seed);
    let message = signed_message(package, version, sha256_hex);
    let signature = signing.sign(message.as_bytes());
    Ok(PackageSignature {
        format: SIGNATURE_FORMAT.to_string(),
        package: package.to_string(),
        version: version.to_string(),
        sha256: sha256_hex.to_ascii_lowercase(),
        public_key: hex(&signing.verifying_key().to_bytes()),
        signature: hex(&signature.to_bytes()),
        publisher: publisher.map(str::to_string),
        signed_at: None,
    })
}

pub fn verify_package_signature(
    public_key_hex: &str,
    package: &str,
    version: &str,
    sha256_hex: &str,
    signature_hex: &str,
) -> Result<(), PackageError> {
    let key_bytes = decode_hex(public_key_hex, 32, "public key")?;
    let signature_bytes = decode_hex(signature_hex, 64, "signature")?;
    validate_hex(sha256_hex, 32, "sha256")?;
    let key_array: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| PackageError::Invalid("public key must be 32 bytes".into()))?;
    let signature_array: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| PackageError::Invalid("signature must be 64 bytes".into()))?;
    let verifying = VerifyingKey::from_bytes(&key_array)
        .map_err(|error| PackageError::Invalid(format!("invalid public key: {error}")))?;
    let signature = Signature::from_bytes(&signature_array);
    let message = signed_message(package, version, &sha256_hex.to_ascii_lowercase());
    verifying
        .verify_strict(message.as_bytes(), &signature)
        .map_err(|_| {
            PackageError::Invalid(
                "signature does not match this package name, version and hash".into(),
            )
        })
}

fn signed_message(package: &str, version: &str, sha256_hex: &str) -> String {
    format!(
        "{SIGNATURE_FORMAT}\n{package}\n{version}\n{}",
        sha256_hex.to_ascii_lowercase()
    )
}

/// Encode a private key seed as a text key file.
pub fn encode_key_file(seed: &[u8; 32]) -> String {
    format!("{KEY_FILE_HEADER}\n{}\n", hex(seed))
}

/// Parse a text key file. Whitespace around lines is ignored.
pub fn decode_key_file(text: &str) -> Result<[u8; 32], PackageError> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    match lines.next() {
        Some(line) if line == KEY_FILE_HEADER => {}
        _ => {
            return Err(PackageError::Invalid(format!(
                "not a Morrow key file: the first line must be `{KEY_FILE_HEADER}`"
            )))
        }
    }
    let Some(encoded) = lines.next() else {
        return Err(PackageError::Invalid(
            "Morrow key file has no key material".into(),
        ));
    };
    if lines.next().is_some() {
        return Err(PackageError::Invalid(
            "Morrow key file has unexpected extra lines".into(),
        ));
    }
    let bytes = decode_hex(encoded, 32, "private key")?;
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&bytes);
    Ok(seed)
}

fn validate_hex(value: &str, bytes: usize, label: &str) -> Result<(), PackageError> {
    decode_hex(value, bytes, label).map(|_| ())
}

fn decode_hex(value: &str, bytes: usize, label: &str) -> Result<Vec<u8>, PackageError> {
    let value = value.trim();
    if value.len() != bytes * 2 {
        return Err(PackageError::Invalid(format!(
            "{label} must be {} hex characters",
            bytes * 2
        )));
    }
    let mut output = Vec::with_capacity(bytes);
    let characters: Vec<char> = value.chars().collect();
    for pair in characters.chunks(2) {
        let high = pair[0].to_digit(16).ok_or_else(|| {
            PackageError::Invalid(format!("{label} contains a non-hex character"))
        })?;
        let low = pair[1].to_digit(16).ok_or_else(|| {
            PackageError::Invalid(format!("{label} contains a non-hex character"))
        })?;
        output.push(((high << 4) | low) as u8);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_round_trips_and_detects_tampering() {
        let seed = [7u8; 32];
        let sha = "ab".repeat(32);
        let signature = sign_package_hash(&seed, "demo", "1.0.0", &sha, Some("alice")).unwrap();
        assert_eq!(signature.public_key, public_key_hex(&seed));
        assert_eq!(signature.publisher.as_deref(), Some("alice"));
        signature.verify().unwrap();

        let text = signature.to_json_pretty().unwrap();
        let parsed = PackageSignature::from_json(&text).unwrap();
        assert_eq!(parsed, signature);

        // A different hash invalidates the signature.
        let mut tampered = signature.clone();
        tampered.sha256 = "cd".repeat(32);
        assert!(tampered.verify().is_err());
        // So does a different version, name or key.
        let mut renamed = signature.clone();
        renamed.package = "other".into();
        assert!(renamed.verify().is_err());
        let mut other_key = signature.clone();
        other_key.public_key = public_key_hex(&[8u8; 32]);
        assert!(other_key.verify().is_err());
        assert!(
            verify_package_signature("zz", "demo", "1.0.0", &sha, &signature.signature).is_err()
        );
    }

    #[test]
    fn key_files_round_trip_and_reject_junk() {
        let seed = [3u8; 32];
        let text = encode_key_file(&seed);
        assert_eq!(decode_key_file(&text).unwrap(), seed);
        assert!(decode_key_file("hello\n").is_err());
        assert!(decode_key_file(&format!("{KEY_FILE_HEADER}\n1234\n")).is_err());
        assert!(
            decode_key_file(&format!("{KEY_FILE_HEADER}\n{}\nextra\n", "0".repeat(64))).is_err()
        );
        assert_eq!(generate_seed().unwrap().len(), 32);
    }
}
