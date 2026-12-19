//! Prebuilt MorrowVM runtime targets, release downloads, the local runtime
//! cache, safe archive extraction and fused-executable compatibility checks.
//!
//! A pure-Morrow fused executable is built from a published `morrowvm-*`
//! archive. The compiler downloads the archive from GitHub release metadata,
//! verifies its SHA-256 when the release publishes one, extracts it without
//! following links or escaping the destination, validates the VM executable,
//! and caches the archive and extracted tree under `<cache>/runtimes/...`.
//! Runtime executables are never run during packaging, including runtimes for
//! other platforms.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use flate2::read::{DeflateDecoder, GzDecoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Release API base used when the environment does not override it.
pub const DEFAULT_RELEASE_API_BASE: &str = "https://api.github.com";
pub const RELEASE_API_BASE_ENV: &str = "MORROW_RELEASE_API_BASE";
pub const RUNTIME_TAG_ENV: &str = "MORROW_RUNTIME_TAG";
/// Marker in `morrowvm` binaries that support VM-fused payloads (C libraries and
/// embedded native-library manifests).
pub const FUSED_VM_RUNTIME_MARKER: &[u8] = b"MORROW-VMFUSE-1\0";
pub const RUNTIME_METADATA_ENV: &str = "MORROW_RUNTIME_METADATA";
pub const OFFLINE_ENV: &str = "MORROW_OFFLINE";
pub const NO_DOWNLOAD_ENV: &str = "MORROW_NO_DOWNLOAD";

/// Marker in the host binary. A fused build rewrites it to `FUSED_HOST_MARK`,
/// so a runtime whose payload was lost can report that instead of running as a
/// plain CLI. Any Morrow 0.6.0+ `morrowvm` binary carries the idle marker.
pub const FUSED_HOST_IDLE: [u8; 16] = *b"MORROW-FUSE-IDLE";
pub const FUSED_HOST_MARK: [u8; 16] = *b"MORROW-FUSE-HOST";

const REPOSITORY: &str = "Sheldevv/Morrow";
const HTTP_TIMEOUT_SECONDS: u64 = 90;
const MAX_METADATA_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 256 * 1024 * 1024;
const MAX_EXTRACTED_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 4096;
// v2 invalidates runtime trees cached by earlier v0.6.2 CLIs so the rebuilt
// v0.6.2 release runtimes (with the evaluator fixes) are downloaded instead of
// silently reusing an old runtime under the same release tag.
const CACHE_SCHEMA: &str = "morrow-runtime-cache-v2";
const CACHE_RECORD_SCHEMA: &str = "morrow-runtime-record-v2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    TarGz,
    Zip,
}

impl ArchiveFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ArchiveFormat::TarGz => "tar.gz",
            ArchiveFormat::Zip => "zip",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeTarget {
    /// Public target identifier used by `--target`.
    pub id: &'static str,
    /// Operating system name used by the release metadata.
    pub platform: &'static str,
    /// Architecture name used by the release metadata.
    pub arch: &'static str,
    /// Published `morrowvm-*` archive name.
    pub archive: &'static str,
    pub format: ArchiveFormat,
    /// File name of the VM executable inside the archive.
    pub executable: &'static str,
}

/// The five official MorrowVM runtime targets. Releases since v0.5.2 publish
/// these `morrowvm-*` archives; v0.6.0 and later runtime executables carry the
/// fused-host marker and payload loader checked by the fuse path. Add a row
/// here (and its native mapping below) to support a new target; the build
/// system, cache and archive lookup read this table instead of hardcoded
/// platform branches.
pub const RUNTIME_TARGETS: &[RuntimeTarget] = &[
    RuntimeTarget {
        id: "linux-x86_64",
        platform: "linux",
        arch: "x86_64",
        archive: "morrowvm-linux-x86_64.tar.gz",
        format: ArchiveFormat::TarGz,
        executable: "morrowvm",
    },
    RuntimeTarget {
        id: "linux-aarch64",
        platform: "linux",
        arch: "aarch64",
        archive: "morrowvm-linux-aarch64.tar.gz",
        format: ArchiveFormat::TarGz,
        executable: "morrowvm",
    },
    RuntimeTarget {
        id: "macos-x86_64",
        platform: "macos",
        arch: "x86_64",
        archive: "morrowvm-macos-x86_64.tar.gz",
        format: ArchiveFormat::TarGz,
        executable: "morrowvm",
    },
    RuntimeTarget {
        id: "macos-aarch64",
        platform: "macos",
        arch: "aarch64",
        archive: "morrowvm-macos-aarch64.tar.gz",
        format: ArchiveFormat::TarGz,
        executable: "morrowvm",
    },
    RuntimeTarget {
        id: "windows-x86_64",
        platform: "windows",
        arch: "x86_64",
        archive: "morrowvm-windows-x86_64.zip",
        format: ArchiveFormat::Zip,
        executable: "morrowvm.exe",
    },
];

pub fn runtime_targets() -> &'static [RuntimeTarget] {
    RUNTIME_TARGETS
}

pub fn resolve_runtime_target(id: &str) -> Option<&'static RuntimeTarget> {
    RUNTIME_TARGETS.iter().find(|target| target.id == id)
}

pub fn runtime_target_ids() -> Vec<&'static str> {
    RUNTIME_TARGETS.iter().map(|target| target.id).collect()
}

/// Expand `--target` values. `all` means every supported runtime target.
/// Duplicates are removed while preserving request order.
pub fn expand_runtime_targets(raw: &[String]) -> Result<Vec<&'static RuntimeTarget>, String> {
    let mut selected: Vec<&'static RuntimeTarget> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for value in raw {
        if value == "all" {
            for target in RUNTIME_TARGETS {
                if !selected.iter().any(|existing| existing.id == target.id) {
                    selected.push(target);
                }
            }
            continue;
        }
        match resolve_runtime_target(value) {
            Some(target) => {
                if !selected.iter().any(|existing| existing.id == target.id) {
                    selected.push(target);
                }
            }
            None => unknown.push(value.clone()),
        }
    }
    if !unknown.is_empty() {
        return Err(format!(
            "unsupported MorrowVM target{} {}; supported targets: {} (or use `all`)",
            if unknown.len() == 1 { "" } else { "s" },
            unknown
                .iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(", "),
            RUNTIME_TARGETS
                .iter()
                .map(|target| target.id)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(selected)
}

/// The runtime target that matches the machine running this compiler, if the
/// platform is one of the published targets.
pub fn host_runtime_target_id() -> Option<&'static str> {
    let arch = std::env::consts::ARCH;
    let os = std::env::consts::OS;
    RUNTIME_TARGETS
        .iter()
        .find(|target| target.arch == arch && target.platform == os)
        .map(|target| target.id)
}

pub fn is_host_runtime_target(id: &str) -> bool {
    host_runtime_target_id() == Some(id)
}

pub fn executable_suffix(target: &RuntimeTarget) -> &'static str {
    if target.platform == "windows" {
        ".exe"
    } else {
        ""
    }
}

/// Native C target used by the C-library fallback path. C-library programs do
/// not go through the MorrowVM runtime; this mapping lets `--fused --target
/// linux-x86_64` select the matching native target and report a missing cross
/// compiler instead of silently building for the host.
pub fn native_target_for_runtime(id: &str) -> Option<&'static str> {
    match id {
        "linux-x86_64" => Some("x86_64-linux-gnu"),
        "linux-aarch64" => Some("aarch64-linux-gnu"),
        "macos-x86_64" => Some("x86_64-macos"),
        "macos-aarch64" => Some("aarch64-macos"),
        "windows-x86_64" => Some("x86_64-windows-gnu"),
        _ => None,
    }
}

/// Human-readable table for `morrow target list`.
pub fn describe_runtime_targets() -> String {
    let mut out =
        String::from("\nMorrowVM runtime targets (for `morrow build --fused --target NAME` and `--fused-vm --target NAME`):\n");
    for target in RUNTIME_TARGETS {
        out.push_str(&format!(
            "  {:<18} {} / {}  {}\n",
            target.id, target.platform, target.arch, target.archive
        ));
    }
    out.push_str("  Use `--target all` to build every MorrowVM target.\n");
    out
}

// ---------------------------------------------------------------------------
// Options, release metadata and HTTP
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct RuntimeOptions {
    /// Runtime cache root, normally `<cache_root>/runtimes`.
    pub cache_root: PathBuf,
    /// Release tag used in metadata URLs and the cache layout, e.g. `v0.6.2`.
    pub release_tag: String,
    /// GitHub API base URL.
    pub release_api_base: String,
    /// Optional local release metadata JSON file (tests, mirrors, offline import).
    pub metadata_path: Option<PathBuf>,
    /// Never access the network; use valid cached runtimes only.
    pub offline: bool,
    /// Download missing runtimes automatically.
    pub allow_download: bool,
}

impl RuntimeOptions {
    pub fn from_env(
        cache_root: PathBuf,
        offline_flag: bool,
        no_download_flag: bool,
        tag_flag: Option<&str>,
    ) -> Self {
        let env_flag = |name: &str| {
            std::env::var(name)
                .map(|value| {
                    let lower = value.trim().to_ascii_lowercase();
                    !(lower.is_empty() || lower == "0" || lower == "false" || lower == "no")
                })
                .unwrap_or(false)
        };
        let release_tag = tag_flag
            .map(str::to_string)
            .or_else(|| {
                std::env::var(RUNTIME_TAG_ENV)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
            })
            .unwrap_or_else(|| format!("v{}", env!("CARGO_PKG_VERSION")));
        let release_api_base = std::env::var(RELEASE_API_BASE_ENV)
            .ok()
            .map(|value| value.trim().trim_end_matches('/').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_RELEASE_API_BASE.to_string());
        let metadata_path = std::env::var_os(RUNTIME_METADATA_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let offline = offline_flag || env_flag(OFFLINE_ENV);
        let no_download = no_download_flag || env_flag(NO_DOWNLOAD_ENV);
        RuntimeOptions {
            cache_root,
            release_tag,
            release_api_base,
            metadata_path,
            offline,
            allow_download: !offline && !no_download,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReleaseAsset {
    pub name: String,
    pub url: Option<String>,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ReleaseMetadata {
    pub tag: String,
    pub assets: Vec<ReleaseAsset>,
    pub download_base: String,
}

impl ReleaseMetadata {
    fn asset(&self, name: &str) -> Option<&ReleaseAsset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    fn asset_url(&self, asset: &ReleaseAsset) -> String {
        asset
            .url
            .clone()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or_else(|| format!("{}/{}", self.download_base, asset.name))
    }
}

struct HttpReply {
    status: u16,
    body: Vec<u8>,
}

fn http_get(url: &str, limit: u64, what: &str) -> Result<HttpReply, String> {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECONDS)))
        .user_agent(concat!("morrow/", env!("CARGO_PKG_VERSION")))
        .build();
    let agent: ureq::Agent = config.into();
    let mut response = agent
        .get(url)
        .header("Accept", "application/vnd.github+json, application/json")
        .call()
        .map_err(|error| format!("cannot reach {what} `{url}`: {error}"))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|error| format!("cannot read {what} `{url}`: {error}"))?;
    Ok(HttpReply { status, body })
}

fn trimmed_body(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim();
    if text.chars().count() > 300 {
        let short: String = text.chars().take(300).collect();
        format!("{short}...")
    } else {
        text.to_string()
    }
}

fn valid_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn normalize_sha256(text: &str) -> Option<String> {
    let trimmed = text.trim().to_ascii_lowercase();
    if valid_sha256(&trimmed) {
        Some(trimmed)
    } else {
        None
    }
}

fn parse_digest(value: &Value) -> Result<Option<String>, String> {
    let Some(text) = value.as_str() else {
        return Ok(None);
    };
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if let Some(hex) = text.strip_prefix("sha256:") {
        normalize_sha256(hex)
            .map(Some)
            .ok_or_else(|| format!("invalid SHA-256 digest `{text}` in release metadata"))
    } else {
        Ok(None)
    }
}

fn parse_release_json(
    text: &str,
    requested_tag: &str,
    fallback_base: &str,
) -> Result<ReleaseMetadata, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("release metadata is not valid JSON: {error}"))?;
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .or_else(|| value.get("tag").and_then(Value::as_str))
        .unwrap_or(requested_tag)
        .to_string();
    let download_base = fallback_base.trim_end_matches('/').to_string();
    let mut assets = Vec::new();

    if let Some(array) = value.get("assets").and_then(Value::as_array) {
        // GitHub Releases API shape.
        for item in array {
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let url = item
                .get("browser_download_url")
                .and_then(Value::as_str)
                .or_else(|| item.get("url").and_then(Value::as_str))
                .map(str::to_string);
            let size = item.get("size").and_then(Value::as_u64);
            let mut sha256 = match item.get("digest") {
                Some(digest) => parse_digest(digest)?,
                None => None,
            };
            if sha256.is_none() {
                if let Some(value) = item.get("sha256").and_then(Value::as_str) {
                    sha256 = Some(normalize_sha256(value).ok_or_else(|| {
                        format!("invalid SHA-256 checksum for `{name}` in release metadata")
                    })?);
                }
            }
            assets.push(ReleaseAsset {
                name: name.to_string(),
                url,
                size,
                sha256,
            });
        }
    } else if let Some(array) = value.get("artifacts").and_then(Value::as_array) {
        // `release-metadata.json` (`morrow-release-metadata-v1`) shape.
        for item in array {
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| item.get("file").and_then(Value::as_str));
            let Some(name) = name else {
                continue;
            };
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| !url.trim().is_empty())
                .map(str::to_string)
                .or_else(|| {
                    item.get("file")
                        .and_then(Value::as_str)
                        .map(|file| format!("{download_base}/{}", file.trim_start_matches('/')))
                });
            let size = item.get("size").and_then(Value::as_u64);
            let sha256 = match item.get("sha256").and_then(Value::as_str) {
                Some(value) => Some(normalize_sha256(value).ok_or_else(|| {
                    format!("invalid SHA-256 checksum for `{name}` in release metadata")
                })?),
                None => None,
            };
            assets.push(ReleaseAsset {
                name: name.to_string(),
                url,
                size,
                sha256,
            });
        }
    } else {
        return Err("release metadata has no `assets` or `artifacts` list".into());
    }

    Ok(ReleaseMetadata {
        tag,
        assets,
        download_base,
    })
}

fn parse_sha256sums(text: &str) -> Result<HashMap<String, String>, String> {
    let mut map = HashMap::new();
    for (line_number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            return Err(format!(
                "invalid SHA256SUMS line {}: expected `<sha256>  <file>`",
                line_number + 1
            ));
        };
        let Some(hash) = normalize_sha256(hash) else {
            return Err(format!(
                "invalid SHA-256 hash on SHA256SUMS line {}",
                line_number + 1
            ));
        };
        let name = name.trim_start_matches('*');
        let name = Path::new(name)
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|| name.to_string());
        map.insert(name, hash);
    }
    Ok(map)
}

// ---------------------------------------------------------------------------
// Runtime manager and cache
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CachePointer {
    schema: String,
    tag: String,
    target: String,
    archive: String,
    archive_sha256: String,
    content: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CacheRecord {
    schema: String,
    tag: String,
    target: String,
    archive: String,
    archive_sha256: String,
    /// Executable path relative to the content directory, with `/` separators.
    executable: String,
    executable_sha256: String,
}

pub struct RuntimeManager {
    options: RuntimeOptions,
    metadata: Option<ReleaseMetadata>,
    metadata_error: Option<String>,
    checksums: Option<HashMap<String, String>>,
    checksum_sources_found: bool,
    checksums_attempted: bool,
    checksum_error: Option<String>,
    counter: u64,
}

impl RuntimeManager {
    pub fn new(options: RuntimeOptions) -> Self {
        RuntimeManager {
            options,
            metadata: None,
            metadata_error: None,
            checksums: None,
            checksum_sources_found: false,
            checksums_attempted: false,
            checksum_error: None,
            counter: 0,
        }
    }

    pub fn options(&self) -> &RuntimeOptions {
        &self.options
    }

    /// Return the cached, validated VM executable for `target`, downloading and
    /// extracting the official runtime archive when necessary.
    pub fn executable_for(&mut self, target: &RuntimeTarget) -> Result<PathBuf, String> {
        if let Some(path) = self.cached_executable(target) {
            return Ok(path);
        }
        if self.options.offline {
            return Err(format!(
                "offline build: no valid cached MorrowVM runtime for target `{}` in `{}` (release {}); run once with network access or populate the cache with `--runtime-tag`",
                target.id,
                self.target_dir(target).display(),
                self.options.release_tag
            ));
        }
        if !self.options.allow_download {
            return Err(format!(
                "no valid cached MorrowVM runtime for target `{}` in `{}` and automatic downloads are disabled (`--no-download`); run once without `--no-download` or populate the cache",
                target.id,
                self.target_dir(target).display()
            ));
        }
        self.download_and_cache(target)
    }

    fn safe_tag(&self) -> Result<String, String> {
        let tag = self.options.release_tag.trim();
        if tag.is_empty()
            || tag == "."
            || tag == ".."
            || tag.contains('/')
            || tag.contains('\\')
            || tag.contains('\0')
        {
            return Err(format!(
                "invalid runtime release tag `{}`; use a tag such as `v0.6.2`",
                self.options.release_tag
            ));
        }
        Ok(tag.to_string())
    }

    fn target_dir(&self, target: &RuntimeTarget) -> PathBuf {
        let tag = self
            .safe_tag()
            .unwrap_or_else(|_| "invalid-tag".to_string());
        self.options.cache_root.join(tag).join(target.id)
    }

    fn cached_executable(&self, target: &RuntimeTarget) -> Option<PathBuf> {
        let tag = self.safe_tag().ok()?;
        let dir = self.target_dir(target);
        let pointer_path = dir.join("current.json");
        if let Ok(text) = std::fs::read_to_string(&pointer_path) {
            if let Ok(pointer) = serde_json::from_str::<CachePointer>(&text) {
                if pointer.schema == CACHE_SCHEMA
                    && pointer.tag == tag
                    && pointer.target == target.id
                    && pointer.archive == target.archive
                {
                    if let Some(content) = safe_cache_component(&pointer.content) {
                        let content_dir = dir.join(content);
                        if let Some(executable) = validate_cache_content(
                            &content_dir,
                            &tag,
                            target,
                            Some(&pointer.archive_sha256),
                        ) {
                            return Some(executable);
                        }
                    }
                }
            }
        }
        // Recover when a pointer was interrupted but a complete content
        // directory exists. Content directories are only renamed into place
        // after the archive, extraction and metadata are all valid.
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        entries.sort();
        entries.reverse();
        for content_dir in entries {
            let Some(name) = content_dir.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if safe_cache_component(name).is_none() {
                continue;
            }
            if let Some(executable) = validate_cache_content(&content_dir, &tag, target, None) {
                return Some(executable);
            }
        }
        None
    }

    fn release(&mut self) -> Result<ReleaseMetadata, String> {
        if let Some(metadata) = &self.metadata {
            return Ok(metadata.clone());
        }
        if let Some(error) = &self.metadata_error {
            return Err(error.clone());
        }
        let result = self.load_release();
        match result {
            Ok(metadata) => {
                self.metadata = Some(metadata.clone());
                Ok(metadata)
            }
            Err(error) => {
                self.metadata_error = Some(error.clone());
                Err(error)
            }
        }
    }

    fn load_release(&self) -> Result<ReleaseMetadata, String> {
        let tag = self.safe_tag()?;
        let fallback_base = format!("https://github.com/{REPOSITORY}/releases/download/{}", tag);
        if let Some(path) = &self.options.metadata_path {
            let text = std::fs::read_to_string(path).map_err(|error| {
                format!(
                    "cannot read runtime release metadata `{}`: {error}",
                    path.display()
                )
            })?;
            return parse_release_json(&text, &tag, &fallback_base);
        }
        let api_base = self.options.release_api_base.trim_end_matches('/');
        let url = format!("{api_base}/repos/{REPOSITORY}/releases/tags/{tag}");
        match http_get(&url, MAX_METADATA_BYTES, "release metadata") {
            Ok(reply) if (200..300).contains(&reply.status) => {
                let text = String::from_utf8_lossy(&reply.body);
                parse_release_json(&text, &tag, &fallback_base)
            }
            Ok(reply) => {
                let status = reply.status;
                let detail = trimmed_body(&reply.body);
                // GitHub's unauthenticated API is rate limited. The release's
                // own `release-metadata.json` asset has the same checksums and
                // download URLs without using the API.
                if api_base == DEFAULT_RELEASE_API_BASE
                    && matches!(status, 403 | 429 | 500 | 502 | 503 | 504)
                {
                    let fallback_url = format!("{fallback_base}/release-metadata.json");
                    if let Ok(fallback) =
                        http_get(&fallback_url, MAX_METADATA_BYTES, "release metadata")
                    {
                        if (200..300).contains(&fallback.status) {
                            let text = String::from_utf8_lossy(&fallback.body);
                            return parse_release_json(&text, &tag, &fallback_base);
                        }
                    }
                }
                let hint = if status == 404 {
                    format!(
                        "release `{tag}` was not found at `{url}`; check `--runtime-tag` or use `--offline` with a cached runtime"
                    )
                } else {
                    format!(
                        "cannot fetch release metadata for `{tag}` from `{url}` (HTTP {status}): {detail}"
                    )
                };
                Err(hint)
            }
            Err(error) => {
                if api_base == DEFAULT_RELEASE_API_BASE {
                    let fallback_url = format!("{fallback_base}/release-metadata.json");
                    if let Ok(fallback) =
                        http_get(&fallback_url, MAX_METADATA_BYTES, "release metadata")
                    {
                        if (200..300).contains(&fallback.status) {
                            let text = String::from_utf8_lossy(&fallback.body);
                            return parse_release_json(&text, &tag, &fallback_base);
                        }
                    }
                }
                Err(format!(
                    "cannot fetch release metadata for `{tag}`: {error}"
                ))
            }
        }
    }

    fn ensure_checksums(&mut self, metadata: &ReleaseMetadata) -> Result<(), String> {
        if self.checksums_attempted {
            if let Some(error) = &self.checksum_error {
                return Err(error.clone());
            }
            return Ok(());
        }
        self.checksums_attempted = true;
        match self.fetch_checksum_sources(metadata) {
            Ok((map, found)) => {
                self.checksums = Some(map);
                self.checksum_sources_found = found;
                Ok(())
            }
            Err(error) => {
                self.checksum_error = Some(error.clone());
                Err(error)
            }
        }
    }

    fn fetch_checksum_sources(
        &self,
        metadata: &ReleaseMetadata,
    ) -> Result<(HashMap<String, String>, bool), String> {
        if let Some(asset) = metadata.asset("SHA256SUMS") {
            let url = metadata.asset_url(asset);
            let reply = http_get(&url, MAX_METADATA_BYTES, "SHA256SUMS")?;
            if !(200..300).contains(&reply.status) {
                return Err(format!(
                    "cannot download SHA256SUMS from `{url}` (HTTP {}): {}",
                    reply.status,
                    trimmed_body(&reply.body)
                ));
            }
            let text = String::from_utf8_lossy(&reply.body);
            return Ok((parse_sha256sums(&text)?, true));
        }
        if let Some(asset) = metadata.asset("release-metadata.json") {
            let url = metadata.asset_url(asset);
            let reply = http_get(&url, MAX_METADATA_BYTES, "release metadata checksums")?;
            if !(200..300).contains(&reply.status) {
                return Err(format!(
                    "cannot download release-metadata.json from `{url}` (HTTP {}): {}",
                    reply.status,
                    trimmed_body(&reply.body)
                ));
            }
            let text = String::from_utf8_lossy(&reply.body);
            let parsed = parse_release_json(&text, &metadata.tag, &metadata.download_base)?;
            let mut map = HashMap::new();
            for entry in parsed.assets {
                if let Some(sha) = entry.sha256 {
                    map.insert(entry.name, sha);
                }
            }
            return Ok((map, true));
        }
        Ok((HashMap::new(), false))
    }

    fn expected_sha256(
        &mut self,
        asset: &ReleaseAsset,
        metadata: &ReleaseMetadata,
    ) -> Result<Option<String>, String> {
        if let Some(sha) = &asset.sha256 {
            return Ok(Some(sha.clone()));
        }
        self.ensure_checksums(metadata)?;
        let map = self.checksums.as_ref().expect("checksums loaded");
        if let Some(sha) = map.get(&asset.name) {
            return Ok(Some(sha.clone()));
        }
        if self.checksum_sources_found {
            return Err(format!(
                "release `{}` checksum metadata does not list `{}`",
                metadata.tag, asset.name
            ));
        }
        Ok(None)
    }

    fn download_and_cache(&mut self, target: &RuntimeTarget) -> Result<PathBuf, String> {
        let metadata = self.release()?;
        let asset = metadata.asset(target.archive).cloned().ok_or_else(|| {
            format!(
                "release `{}` has no runtime asset `{}` for target `{}`; available morrowvm assets: {}",
                metadata.tag,
                target.archive,
                target.id,
                {
                    let assets: Vec<&str> = metadata
                        .assets
                        .iter()
                        .map(|asset| asset.name.as_str())
                        .filter(|name| name.starts_with("morrowvm-"))
                        .collect();
                    if assets.is_empty() {
                        "none".to_string()
                    } else {
                        assets.join(", ")
                    }
                }
            )
        })?;
        let expected_sha = self.expected_sha256(&asset, &metadata)?;
        let url = metadata.asset_url(&asset);
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(format!(
                "release asset `{}` has unsupported download URL `{}`",
                asset.name, url
            ));
        }

        let tag = self.safe_tag()?;
        let dir = self.target_dir(target);
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("cannot create runtime cache `{}`: {error}", dir.display()))?;
        // Remove stale staging directories left by interrupted earlier builds.
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    if name.starts_with(".staging-") {
                        let _ = std::fs::remove_dir_all(&path);
                    }
                }
            }
        }
        self.counter += 1;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let staging = dir.join(format!(
            ".staging-{}-{stamp}-{}",
            std::process::id(),
            self.counter
        ));
        std::fs::create_dir_all(staging.join("archive")).map_err(|error| {
            format!(
                "cannot create runtime staging directory `{}`: {error}",
                staging.display()
            )
        })?;
        let result = self.populate_staging(
            target,
            &metadata,
            &asset,
            &url,
            expected_sha.as_deref(),
            &staging,
            &dir,
            &tag,
        );
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staging);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn populate_staging(
        &mut self,
        target: &RuntimeTarget,
        metadata: &ReleaseMetadata,
        asset: &ReleaseAsset,
        url: &str,
        expected_sha: Option<&str>,
        staging: &Path,
        target_dir: &Path,
        tag: &str,
    ) -> Result<PathBuf, String> {
        let reply = http_get(url, MAX_ARCHIVE_BYTES, "MorrowVM runtime archive")?;
        if !(200..300).contains(&reply.status) {
            return Err(format!(
                "cannot download runtime archive `{}` from `{url}` (HTTP {}): {}",
                asset.name,
                reply.status,
                trimmed_body(&reply.body)
            ));
        }
        let bytes = reply.body;
        if bytes.is_empty() {
            return Err(format!(
                "downloaded runtime archive `{}` is empty; download discarded",
                asset.name
            ));
        }
        if let Some(expected_size) = asset.size {
            if expected_size > 0 && bytes.len() as u64 != expected_size {
                return Err(format!(
                    "runtime archive `{}` size mismatch: release metadata says {} bytes, download is {} bytes; download discarded",
                    asset.name,
                    expected_size,
                    bytes.len()
                ));
            }
        }
        let actual_sha = morrow_package::hex(&morrow_package::sha256(&bytes));
        if let Some(expected) = expected_sha {
            if actual_sha != expected {
                return Err(format!(
                    "SHA-256 mismatch for runtime archive `{}`: expected {}, got {}; download discarded",
                    asset.name, expected, actual_sha
                ));
            }
        } else {
            eprintln!(
                "morrow: warning: release `{}` provides no SHA-256 checksum for `{}`; the archive is validated by safe extraction and runtime checks",
                metadata.tag, asset.name
            );
        }
        let archive_path = staging.join("archive").join(target.archive);
        let partial_path = staging
            .join("archive")
            .join(format!("{}.part", target.archive));
        {
            use std::io::Write;
            let mut file = std::fs::File::create(&partial_path).map_err(|error| {
                format!(
                    "cannot write runtime archive staging file `{}`: {error}",
                    partial_path.display()
                )
            })?;
            file.write_all(&bytes)
                .map_err(|error| format!("cannot write `{}`: {error}", partial_path.display()))?;
            file.sync_all()
                .map_err(|error| format!("cannot flush `{}`: {error}", partial_path.display()))?;
        }
        std::fs::rename(&partial_path, &archive_path).map_err(|error| {
            format!(
                "cannot finish staging runtime archive `{}`: {error}",
                archive_path.display()
            )
        })?;

        let tree_dir = staging.join("tree");
        std::fs::create_dir_all(&tree_dir)
            .map_err(|error| format!("cannot create extraction directory: {error}"))?;
        extract_archive(&bytes, target.format, &tree_dir).map_err(|error| {
            format!(
                "invalid runtime archive `{}` for target `{}`: {error}",
                target.archive, target.id
            )
        })?;
        let record_executable = locate_runtime_executable(&tree_dir, target)?;
        let relative_without_tree = record_executable
            .strip_prefix("tree/")
            .unwrap_or(&record_executable);
        let executable_path = tree_dir.join(relative_without_tree);
        let executable_bytes = std::fs::read(&executable_path).map_err(|error| {
            format!(
                "cannot read extracted runtime `{}`: {error}",
                executable_path.display()
            )
        })?;
        if executable_bytes.is_empty() || !contains_bytes(&executable_bytes, &FUSED_HOST_IDLE) {
            return Err(format!(
                "runtime archive `{}` does not contain a fused-capable MorrowVM executable `{}` (missing MORROW-FUSE-IDLE marker); use a v0.6.0 or newer runtime release",
                target.archive, target.executable
            ));
        }
        let executable_sha = morrow_package::hex(&morrow_package::sha256(&executable_bytes));
        let record = CacheRecord {
            schema: CACHE_RECORD_SCHEMA.to_string(),
            tag: tag.to_string(),
            target: target.id.to_string(),
            archive: target.archive.to_string(),
            archive_sha256: actual_sha.clone(),
            executable: record_executable,
            executable_sha256: executable_sha,
        };
        let record_text = serde_json::to_string_pretty(&record)
            .map_err(|error| format!("cannot serialize runtime cache record: {error}"))?;
        let record_path = staging.join("meta.json");
        std::fs::write(&record_path, format!("{record_text}\n")).map_err(|error| {
            format!(
                "cannot write runtime cache record `{}`: {error}",
                record_path.display()
            )
        })?;

        let content_dir = target_dir.join(&actual_sha);
        if content_dir.exists() {
            if validate_cache_content(&content_dir, tag, target, Some(&actual_sha)).is_some() {
                let _ = std::fs::remove_dir_all(staging);
            } else {
                let _ = std::fs::remove_dir_all(&content_dir);
                std::fs::rename(staging, &content_dir).map_err(|error| {
                    format!(
                        "cannot store runtime cache `{}`: {error}",
                        content_dir.display()
                    )
                })?;
            }
        } else {
            std::fs::rename(staging, &content_dir).map_err(|error| {
                format!(
                    "cannot store runtime cache `{}`: {error}",
                    content_dir.display()
                )
            })?;
        }

        let pointer = CachePointer {
            schema: CACHE_SCHEMA.to_string(),
            tag: tag.to_string(),
            target: target.id.to_string(),
            archive: target.archive.to_string(),
            archive_sha256: actual_sha.clone(),
            content: actual_sha,
        };
        write_cache_pointer(target_dir, &pointer)?;
        let meta = std::fs::read_to_string(content_dir.join("meta.json")).map_err(|error| {
            format!(
                "cannot read stored runtime cache record `{}`: {error}",
                content_dir.display()
            )
        })?;
        let record: CacheRecord = serde_json::from_str(&meta).map_err(|error| {
            format!(
                "stored runtime cache record `{}` is invalid: {error}",
                content_dir.display()
            )
        })?;
        let relative = record
            .executable
            .strip_prefix("tree/")
            .unwrap_or(&record.executable);
        Ok(content_dir.join("tree").join(relative))
    }
}

fn safe_cache_component(name: &str) -> Option<&str> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        None
    } else {
        Some(name)
    }
}

fn validate_cache_content(
    content_dir: &Path,
    tag: &str,
    target: &RuntimeTarget,
    expected_archive_sha: Option<&str>,
) -> Option<PathBuf> {
    let meta_text = std::fs::read_to_string(content_dir.join("meta.json")).ok()?;
    let record: CacheRecord = serde_json::from_str(&meta_text).ok()?;
    if record.schema != CACHE_RECORD_SCHEMA
        || record.tag != tag
        || record.target != target.id
        || record.archive != target.archive
    {
        return None;
    }
    if let Some(expected) = expected_archive_sha {
        if record.archive_sha256 != expected {
            return None;
        }
    }
    let relative = record.executable.strip_prefix("tree/")?;
    let components = safe_entry_components(relative).ok()?;
    let executable = components
        .iter()
        .fold(content_dir.join("tree"), |path, component| {
            path.join(component)
        });
    let metadata = std::fs::symlink_metadata(&executable).ok()?;
    if !metadata.is_file() {
        return None;
    }
    if executable.file_name().and_then(|name| name.to_str()) != Some(target.executable) {
        return None;
    }
    let bytes = std::fs::read(&executable).ok()?;
    if bytes.is_empty() || !contains_bytes(&bytes, &FUSED_HOST_IDLE) {
        return None;
    }
    if morrow_package::hex(&morrow_package::sha256(&bytes)) != record.executable_sha256 {
        return None;
    }
    // Keep the archive beside the extracted tree when present; it is what the
    // cache record says was extracted.
    let archive = content_dir.join("archive").join(target.archive);
    if archive.is_file() {
        let archived = std::fs::read(&archive).ok()?;
        if morrow_package::hex(&morrow_package::sha256(&archived)) != record.archive_sha256 {
            return None;
        }
    }
    Some(executable)
}

fn write_cache_pointer(target_dir: &Path, pointer: &CachePointer) -> Result<(), String> {
    let text = serde_json::to_string_pretty(pointer)
        .map_err(|error| format!("cannot serialize runtime cache pointer: {error}"))?;
    let final_path = target_dir.join("current.json");
    let temporary = target_dir.join(format!(
        ".current-{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::write(&temporary, format!("{text}\n")).map_err(|error| {
        format!(
            "cannot write runtime cache pointer `{}`: {error}",
            temporary.display()
        )
    })?;
    #[cfg(windows)]
    {
        if final_path.exists() {
            let _ = std::fs::remove_file(&final_path);
        }
    }
    std::fs::rename(&temporary, &final_path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!(
            "cannot update runtime cache pointer `{}`: {error}",
            final_path.display()
        )
    })
}

// ---------------------------------------------------------------------------
// Safe archive extraction
// ---------------------------------------------------------------------------

/// Extract a runtime archive without allowing absolute paths, parent
/// components, links or zip bombs. Only regular files and directories are
/// accepted.
pub fn extract_archive(
    archive: &[u8],
    format: ArchiveFormat,
    destination: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(destination)
        .map_err(|error| format!("cannot create extraction directory: {error}"))?;
    match format {
        ArchiveFormat::TarGz => extract_tar_gz(archive, destination),
        ArchiveFormat::Zip => extract_zip(archive, destination),
    }
}

struct ExtractionState {
    files: HashSet<PathBuf>,
    total_bytes: u64,
    entry_count: usize,
}

impl ExtractionState {
    fn new() -> Self {
        ExtractionState {
            files: HashSet::new(),
            total_bytes: 0,
            entry_count: 0,
        }
    }

    fn count_entry(&mut self) -> Result<(), String> {
        self.entry_count += 1;
        if self.entry_count > MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "archive has more than {MAX_ARCHIVE_ENTRIES} entries"
            ));
        }
        Ok(())
    }

    fn add_bytes(&mut self, size: u64) -> Result<(), String> {
        self.total_bytes = self
            .total_bytes
            .checked_add(size)
            .ok_or_else(|| "archive expands to an invalid size".to_string())?;
        if self.total_bytes > MAX_EXTRACTED_BYTES {
            return Err(format!(
                "archive expands beyond the {} MiB extraction limit",
                MAX_EXTRACTED_BYTES / (1024 * 1024)
            ));
        }
        Ok(())
    }
}

fn extract_tar_gz(archive: &[u8], destination: &Path) -> Result<(), String> {
    let mut decoder = GzDecoder::new(Cursor::new(archive));
    let mut state = ExtractionState::new();
    let mut zero_blocks = 0usize;
    let mut next_name: Option<String> = None;
    loop {
        let mut header = [0u8; 512];
        match read_exact_or_eof(&mut decoder, &mut header)? {
            0 => break,
            512 => {}
            _ => return Err("truncated tar header".into()),
        }
        if header.iter().all(|byte| *byte == 0) {
            zero_blocks += 1;
            if zero_blocks >= 2 {
                break;
            }
            continue;
        }
        zero_blocks = 0;
        verify_tar_checksum(&header)?;
        let size = parse_tar_octal(&header[124..136], "size")?;
        if size > MAX_EXTRACTED_FILE_BYTES {
            return Err(format!(
                "archive entry is larger than {} MiB",
                MAX_EXTRACTED_FILE_BYTES / (1024 * 1024)
            ));
        }
        let typeflag = header[156];
        let raw_name = tar_header_name(&header);
        let data = read_tar_data(&mut decoder, size)?;

        match typeflag {
            b'x' | b'g' => {
                if typeflag == b'x' {
                    if let Some(path) = pax_path(&data)? {
                        next_name = Some(path);
                    }
                }
                continue;
            }
            b'L' => {
                let name = String::from_utf8(data)
                    .map_err(|_| "tar long name is not valid UTF-8".to_string())?;
                next_name = Some(name.trim_end_matches('\0').to_string());
                continue;
            }
            _ => {}
        }

        let name = next_name.take().unwrap_or(raw_name);
        match typeflag {
            b'0' | 0 | b'7' => {
                state.count_entry()?;
                if data.len() as u64 > MAX_EXTRACTED_FILE_BYTES {
                    return Err(format!("archive entry `{name}` is too large"));
                }
                state.add_bytes(data.len() as u64)?;
                let executable = (parse_tar_octal(&header[100..108], "mode")? & 0o111) != 0;
                write_archive_file(destination, &name, &data, executable, &mut state)?;
            }
            b'5' => {
                state.count_entry()?;
                // Directories are created implicitly by file entries. Validate
                // the path anyway so a malicious directory name is rejected.
                let components = safe_entry_components(&name)?;
                if components.is_empty() {
                    continue;
                }
                let path = components
                    .iter()
                    .fold(destination.to_path_buf(), |path, part| path.join(part));
                ensure_inside(destination, &path)?;
                std::fs::create_dir_all(&path)
                    .map_err(|error| format!("cannot create archive directory: {error}"))?;
            }
            b'1' | b'2' => {
                return Err(format!(
                    "archive entry `{name}` is a link; links are not allowed in runtime archives"
                ));
            }
            other => {
                return Err(format!(
                    "archive entry `{name}` has unsupported tar type `{}`",
                    (other as char).escape_default()
                ));
            }
        }
    }
    Ok(())
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, String> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => return Ok(filled),
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("cannot decompress gzip archive: {error}")),
        }
    }
    Ok(filled)
}

fn read_tar_data<R: Read>(reader: &mut R, size: u64) -> Result<Vec<u8>, String> {
    let size = usize::try_from(size).map_err(|_| "archive entry size is too large".to_string())?;
    let mut data = vec![0u8; size];
    let read = read_exact_or_eof(reader, &mut data)?;
    if read != size {
        return Err("truncated tar entry data".into());
    }
    let padding = (512 - (size % 512)) % 512;
    if padding > 0 {
        let mut skip = [0u8; 512];
        let got = read_exact_or_eof(reader, &mut skip[..padding])?;
        if got != padding {
            return Err("truncated tar entry padding".into());
        }
    }
    Ok(data)
}

fn verify_tar_checksum(header: &[u8; 512]) -> Result<(), String> {
    let expected = parse_tar_octal(&header[148..156], "checksum")?;
    let actual: u64 = header
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                b' ' as u64
            } else {
                *byte as u64
            }
        })
        .sum();
    if expected != actual {
        return Err("tar header checksum mismatch; archive is corrupt".into());
    }
    Ok(())
}

fn parse_tar_octal(field: &[u8], what: &str) -> Result<u64, String> {
    // GNU base-256 encoding for large values is not expected for small runtime
    // archives; reject it rather than misparse.
    if field.first().is_some_and(|byte| byte & 0x80 != 0) {
        return Err(format!("unsupported base-256 tar {what} field"));
    }
    let text: String = field
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as char)
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| format!("invalid tar {what} field"))
}

fn tar_header_name(header: &[u8; 512]) -> String {
    let name_bytes = &header[0..100];
    let name_end = name_bytes.iter().position(|byte| *byte == 0).unwrap_or(100);
    let name = String::from_utf8_lossy(&name_bytes[..name_end]).to_string();
    let prefix_bytes = &header[345..500];
    let prefix_end = prefix_bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(prefix_bytes.len());
    let prefix = String::from_utf8_lossy(&prefix_bytes[..prefix_end]);
    if prefix.is_empty() {
        name
    } else if name.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn pax_path(data: &[u8]) -> Result<Option<String>, String> {
    let text = String::from_utf8(data.to_vec())
        .map_err(|_| "tar PAX extended header is not valid UTF-8".to_string())?;
    let mut remaining = text.as_str();
    let mut path = None;
    while !remaining.is_empty() {
        let Some(space) = remaining.find(' ') else {
            return Err("invalid tar PAX extended header".into());
        };
        let length: usize = remaining[..space]
            .parse()
            .map_err(|_| "invalid tar PAX record length".to_string())?;
        if length == 0 || length > remaining.len() {
            return Err("invalid tar PAX record length".into());
        }
        let record = &remaining[..length];
        remaining = &remaining[length..];
        let record = record.strip_suffix('\n').unwrap_or(record);
        let Some((_, pair)) = record.split_once(' ') else {
            continue;
        };
        if let Some(value) = pair.strip_prefix("path=") {
            path = Some(value.to_string());
        }
    }
    Ok(path)
}

fn extract_zip(archive: &[u8], destination: &Path) -> Result<(), String> {
    let eocd = find_zip_eocd(archive)
        .ok_or_else(|| "not a ZIP archive (missing end-of-central-directory record)".to_string())?;
    if archive.len() < eocd + 22 {
        return Err("truncated ZIP end-of-central-directory record".into());
    }
    let disk_number = zip_u16(archive, eocd + 4)?;
    let central_disk = zip_u16(archive, eocd + 6)?;
    let entries_disk = zip_u16(archive, eocd + 8)?;
    let entries_total = zip_u16(archive, eocd + 10)?;
    let central_size = zip_u32(archive, eocd + 12)?;
    let central_offset = zip_u32(archive, eocd + 16)?;
    if disk_number != 0 || central_disk != 0 || entries_disk != entries_total {
        return Err("multi-disk ZIP archives are not supported".into());
    }
    if entries_total == u16::MAX || central_size == u32::MAX || central_offset == u32::MAX {
        return Err("ZIP64 runtime archives are not supported".into());
    }
    if entries_total as usize > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "archive has more than {MAX_ARCHIVE_ENTRIES} entries"
        ));
    }
    let central_start = central_offset as usize;
    let central_end = central_start
        .checked_add(central_size as usize)
        .ok_or_else(|| "invalid ZIP central directory offset".to_string())?;
    if central_end > archive.len() || central_end > eocd {
        return Err("ZIP central directory is outside the archive".into());
    }

    let mut state = ExtractionState::new();
    let mut offset = central_start;
    for _ in 0..entries_total {
        if offset + 46 > archive.len() || archive.get(offset..offset + 4) != Some(b"PK\x01\x02") {
            return Err("invalid ZIP central directory entry".into());
        }
        let flags = zip_u16(archive, offset + 8)?;
        if flags & 0x1 != 0 {
            return Err("encrypted ZIP entries are not supported".into());
        }
        let method = zip_u16(archive, offset + 10)?;
        let crc_expected = zip_u32(archive, offset + 16)?;
        let compressed_size = zip_u32(archive, offset + 20)? as usize;
        let uncompressed_size = zip_u32(archive, offset + 24)? as usize;
        let name_len = zip_u16(archive, offset + 28)? as usize;
        let extra_len = zip_u16(archive, offset + 30)? as usize;
        let comment_len = zip_u16(archive, offset + 32)? as usize;
        let external_attrs = zip_u32(archive, offset + 38)?;
        let local_offset = zip_u32(archive, offset + 42)? as usize;
        let name_start = offset + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > archive.len() {
            return Err("truncated ZIP central directory entry".into());
        }
        let raw_name = &archive[name_start..name_end];
        if std::str::from_utf8(raw_name).is_err() {
            return Err("ZIP entry name is not valid UTF-8".into());
        }
        let name = String::from_utf8_lossy(raw_name).replace('\\', "/");
        offset = name_end + extra_len + comment_len;

        let unix_mode = (external_attrs >> 16) & 0xffff;
        let file_type = unix_mode & 0o170000;
        if file_type == 0o120000 {
            return Err(format!(
                "ZIP entry `{name}` is a symbolic link; links are not allowed"
            ));
        }
        let is_directory = name.ends_with('/') || file_type == 0o040000;
        if is_directory {
            state.count_entry()?;
            let components = safe_entry_components(&name)?;
            if components.is_empty() {
                continue;
            }
            let path = components
                .iter()
                .fold(destination.to_path_buf(), |path, part| path.join(part));
            ensure_inside(destination, &path)?;
            std::fs::create_dir_all(&path)
                .map_err(|error| format!("cannot create archive directory: {error}"))?;
            continue;
        }

        state.count_entry()?;
        if uncompressed_size as u64 > MAX_EXTRACTED_FILE_BYTES {
            return Err(format!("archive entry `{name}` is too large"));
        }
        state.add_bytes(uncompressed_size as u64)?;
        if local_offset + 30 > archive.len()
            || archive.get(local_offset..local_offset + 4) != Some(b"PK\x03\x04".as_slice())
        {
            return Err(format!(
                "invalid ZIP local header for `{name}`: offset {local_offset}, magic {:?}",
                archive.get(local_offset..local_offset + 4)
            ));
        }
        let local_flags = zip_u16(archive, local_offset + 6)?;
        if local_flags & 0x1 != 0 {
            return Err(format!("encrypted ZIP entry `{name}` is not supported"));
        }
        let local_name_len = zip_u16(archive, local_offset + 26)? as usize;
        let local_extra_len = zip_u16(archive, local_offset + 28)? as usize;
        let data_start = local_offset + 30 + local_name_len + local_extra_len;
        let data_end = data_start
            .checked_add(compressed_size)
            .ok_or_else(|| format!("invalid ZIP data range for `{name}`"))?;
        if data_end > archive.len() {
            return Err(format!("truncated ZIP entry data for `{name}`"));
        }
        let local_name_end = local_offset + 30 + local_name_len;
        if local_name_end > archive.len() || &archive[local_offset + 30..local_name_end] != raw_name
        {
            return Err(format!("ZIP local header name mismatch for `{name}`"));
        }
        let compressed = &archive[data_start..data_end];
        let bytes = match method {
            0 => {
                if compressed.len() != uncompressed_size {
                    return Err(format!("stored ZIP entry `{name}` has inconsistent sizes"));
                }
                compressed.to_vec()
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed);
                let mut output = Vec::with_capacity(uncompressed_size.min(1024 * 1024));
                let mut limited = decoder.by_ref().take((uncompressed_size as u64) + 1);
                limited
                    .read_to_end(&mut output)
                    .map_err(|error| format!("cannot decompress ZIP entry `{name}`: {error}"))?;
                if output.len() != uncompressed_size {
                    return Err(format!(
                        "ZIP entry `{name}` decompressed to {} bytes, expected {uncompressed_size}",
                        output.len()
                    ));
                }
                output
            }
            other => {
                return Err(format!(
                    "ZIP entry `{name}` uses unsupported compression method {other}"
                ));
            }
        };
        if crc32(&bytes) != crc_expected {
            return Err(format!("ZIP entry `{name}` failed its CRC-32 check"));
        }
        let executable = (unix_mode & 0o111) != 0;
        write_archive_file(destination, &name, &bytes, executable, &mut state)?;
    }
    Ok(())
}

fn find_zip_eocd(archive: &[u8]) -> Option<usize> {
    if archive.len() < 22 {
        return None;
    }
    let start = archive.len().saturating_sub(22 + u16::MAX as usize);
    let mut index = archive.len() - 22;
    loop {
        if archive.get(index..index + 4) == Some(b"PK\x05\x06") {
            // Prefer a record whose comment length fits the archive.
            let comment_len =
                u16::from_le_bytes([archive[index + 20], archive[index + 21]]) as usize;
            if index + 22 + comment_len == archive.len() {
                return Some(index);
            }
        }
        if index == start {
            break;
        }
        index -= 1;
    }
    None
}

fn zip_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated ZIP archive".to_string())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn zip_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated ZIP archive".to_string())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in bytes {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Normalize and validate an archive entry name. Both `/` and `\` are treated
/// as separators so a Windows-style traversal cannot slip through.
fn safe_entry_components(name: &str) -> Result<Vec<String>, String> {
    if name.contains('\0') {
        return Err(format!("archive entry `{name}` contains a NUL byte"));
    }
    let normalized = name.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("archive entry `{name}` is an absolute path"));
    }
    if normalized.len() >= 2 {
        let bytes = normalized.as_bytes();
        if bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return Err(format!("archive entry `{name}` has a drive prefix"));
        }
    }
    let mut components = Vec::new();
    for component in normalized.split('/') {
        if component.is_empty() || component == "." {
            continue;
        }
        if component == ".." {
            return Err(format!(
                "archive entry `{name}` contains a parent-directory component"
            ));
        }
        if component.contains(':') {
            return Err(format!(
                "archive entry `{name}` contains a disallowed colon"
            ));
        }
        components.push(component.to_string());
    }
    if components.is_empty() {
        return Err(format!("archive entry `{name}` has an empty path"));
    }
    Ok(components)
}

fn ensure_inside(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| format!("archive path `{}` escapes the destination", path.display()))?;
    for component in relative.components() {
        match component {
            Component::Normal(_) => {}
            _ => {
                return Err(format!(
                    "archive path `{}` escapes the destination",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn write_archive_file(
    destination: &Path,
    name: &str,
    bytes: &[u8],
    executable: bool,
    state: &mut ExtractionState,
) -> Result<(), String> {
    let components = safe_entry_components(name)?;
    let path = components
        .iter()
        .fold(destination.to_path_buf(), |path, part| path.join(part));
    ensure_inside(destination, &path)?;
    if !state.files.insert(path.clone()) {
        return Err(format!("archive contains duplicate entry `{name}`"));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create directory for `{name}`: {error}"))?;
    }
    std::fs::write(&path, bytes)
        .map_err(|error| format!("cannot write extracted file `{name}`: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
            .map_err(|error| format!("cannot set permissions on `{name}`: {error}"))?;
    }
    #[cfg(not(unix))]
    {
        let _ = executable;
    }
    Ok(())
}

/// Find the VM executable in an extracted archive tree. The returned path is
/// `tree/<relative path>` for storage in the cache record.
fn locate_runtime_executable(tree_dir: &Path, target: &RuntimeTarget) -> Result<String, String> {
    let mut matches = Vec::new();
    collect_runtime_candidates(tree_dir, tree_dir, target.executable, &mut matches)?;
    matches.sort();
    match matches.len() {
        0 => Err(format!(
            "archive does not contain the expected `{}` executable",
            target.executable
        )),
        1 => Ok(format!("tree/{}", matches[0].replace('\\', "/"))),
        _ => Err(format!(
            "archive contains more than one `{}` executable: {}",
            target.executable,
            matches
                .iter()
                .map(|path| format!("`{path}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn collect_runtime_candidates(
    root: &Path,
    directory: &Path,
    executable: &str,
    out: &mut Vec<String>,
) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read extracted archive: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot read extracted archive: {error}"))?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect extracted archive: {error}"))?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "extracted archive contains a symbolic link `{}`",
                path.display()
            ));
        }
        if metadata.is_dir() {
            collect_runtime_candidates(root, &path, executable, out)?;
        } else if metadata.is_file()
            && path.file_name().and_then(|name| name.to_str()) == Some(executable)
        {
            let relative = path
                .strip_prefix(root)
                .map_err(|_| "extracted path escaped the archive root".to_string())?;
            out.push(relative.to_string_lossy().to_string());
        }
    }
    Ok(())
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_lists_exactly_the_five_published_targets() {
        let ids = runtime_target_ids();
        assert_eq!(
            ids,
            vec![
                "linux-x86_64",
                "linux-aarch64",
                "macos-x86_64",
                "macos-aarch64",
                "windows-x86_64"
            ]
        );
        assert!(resolve_runtime_target("windows-aarch64").is_none());
        assert_eq!(
            resolve_runtime_target("windows-x86_64").unwrap().archive,
            "morrowvm-windows-x86_64.zip"
        );
        assert_eq!(
            resolve_runtime_target("linux-aarch64").unwrap().archive,
            "morrowvm-linux-aarch64.tar.gz"
        );
        for target in RUNTIME_TARGETS {
            let expected = if target.platform == "windows" {
                format!("morrowvm-{}-{}.zip", target.platform, target.arch)
            } else {
                format!("morrowvm-{}-{}.tar.gz", target.platform, target.arch)
            };
            assert_eq!(target.archive, expected);
        }
    }

    #[test]
    fn expansion_supports_all_deduplicates_and_rejects_unknown_targets() {
        let all = expand_runtime_targets(&["all".into()]).unwrap();
        assert_eq!(all.len(), 5);
        let repeated =
            expand_runtime_targets(&["linux-x86_64".into(), "linux-x86_64".into()]).unwrap();
        assert_eq!(repeated.len(), 1);
        let error = expand_runtime_targets(&["linux-x86_64".into(), "windows-aarch64".into()])
            .expect_err("unsupported target");
        assert!(error.contains("windows-aarch64"), "{error}");
        assert!(error.contains("supported targets"), "{error}");
    }

    #[test]
    fn entry_paths_reject_traversal_absolute_drives_and_nul() {
        for bad in [
            "../escape",
            "dir/../../escape",
            "/etc/passwd",
            "\\windows\\system32",
            "C:/temp/file",
            "a\0b",
        ] {
            assert!(safe_entry_components(bad).is_err(), "{bad}");
        }
        assert_eq!(
            safe_entry_components("./dir//morrowvm").unwrap(),
            vec!["dir", "morrowvm"]
        );
    }

    #[test]
    fn checksum_parser_reads_sha256sums_lines() {
        let hash = "a".repeat(64);
        let parsed = parse_sha256sums(&format!(
            "# comment\n{hash}  morrowvm-linux-x86_64.tar.gz\n{} *morrowvm-windows-x86_64.zip\n",
            "b".repeat(64)
        ))
        .unwrap();
        assert_eq!(parsed.get("morrowvm-linux-x86_64.tar.gz").unwrap(), &hash);
        assert!(parsed.contains_key("morrowvm-windows-x86_64.zip"));
        assert!(parse_sha256sums("not-a-hash file.zip").is_err());
    }

    #[test]
    fn release_metadata_accepts_github_and_artifact_shapes() {
        let github = r#"{
            "tag_name": "v0.6.0",
            "assets": [
                {"name": "morrowvm-linux-x86_64.tar.gz", "browser_download_url": "https://example.test/a", "size": 10, "digest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
            ]
        }"#;
        let parsed = parse_release_json(github, "v0.6.0", "https://example.test").unwrap();
        assert_eq!(parsed.assets.len(), 1);
        let expected = "a".repeat(64);
        assert_eq!(parsed.assets[0].sha256.as_deref(), Some(expected.as_str()));

        let artifact = r#"{
            "tag": "v0.6.0",
            "artifacts": [
                {"name": "morrowvm-linux-x86_64.tar.gz", "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "size": 10, "url": ""}
            ]
        }"#;
        let parsed = parse_release_json(artifact, "v0.6.0", "https://example.test").unwrap();
        assert_eq!(parsed.assets[0].url, None);
        assert_eq!(
            parsed.asset_url(&parsed.assets[0]),
            "https://example.test/morrowvm-linux-x86_64.tar.gz"
        );
    }

    fn tar_header(name: &str, size: usize, mode: u32, typeflag: u8) -> [u8; 512] {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        let mode_text = format!("{mode:07o}\0");
        header[100..108].copy_from_slice(mode_text.as_bytes());
        let uid = b"0000000\0";
        header[108..116].copy_from_slice(uid);
        header[116..124].copy_from_slice(uid);
        let size_text = format!("{size:011o}\0");
        header[124..136].copy_from_slice(size_text.as_bytes());
        let mtime = b"00000000000\0";
        header[136..148].copy_from_slice(mtime);
        header[148..156].copy_from_slice(b"        ");
        header[156] = typeflag;
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u64 = header.iter().map(|byte| *byte as u64).sum();
        let checksum_text = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(checksum_text.as_bytes());
        header
    }

    fn tar_archive(entries: &[(&str, &[u8], u32, u8)]) -> Vec<u8> {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;
        let mut raw = Vec::new();
        for (name, bytes, mode, kind) in entries {
            let header = tar_header(name, bytes.len(), *mode, *kind);
            raw.extend_from_slice(&header);
            raw.extend_from_slice(bytes);
            let padding = (512 - (bytes.len() % 512)) % 512;
            raw.extend(std::iter::repeat(0u8).take(padding));
        }
        raw.extend(std::iter::repeat(0u8).take(1024));
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&raw).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn tar_extraction_finds_nested_executable_and_rejects_traversal() {
        let directory =
            std::env::temp_dir().join(format!("morrow-runtime-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let archive = tar_archive(&[
            ("morrowvm-linux-x86_64/LICENSE", b"license", 0o644, b'0'),
            ("morrowvm-linux-x86_64/morrowvm", &[b'x'; 16], 0o755, b'0'),
        ]);
        extract_archive(&archive, ArchiveFormat::TarGz, &directory).unwrap();
        assert!(directory.join("morrowvm-linux-x86_64/morrowvm").is_file());
        assert!(directory.join("morrowvm-linux-x86_64/LICENSE").is_file());

        let evil = tar_archive(&[("../escaped", b"bad", 0o644, b'0')]);
        let error = extract_archive(&evil, ArchiveFormat::TarGz, &directory).unwrap_err();
        assert!(error.contains("parent-directory"), "{error}");
        let link = tar_archive(&[("morrowvm", b"/etc/passwd", 0o777, b'2')]);
        let error = extract_archive(&link, ArchiveFormat::TarGz, &directory).unwrap_err();
        assert!(error.contains("link"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn zip_archive(name: &str, data: &[u8], method: u16) -> Vec<u8> {
        use flate2::write::DeflateEncoder;
        use flate2::Compression;
        use std::io::Write;
        let compressed = if method == 8 {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        } else {
            data.to_vec()
        };
        let crc = crc32(data);
        let mut out = Vec::new();
        // Local file header.
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&compressed);
        let central_offset = out.len();
        let central_size = 46 + name.len();
        out.extend_from_slice(b"PK\x01\x02");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        let central_end = out.len();
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(central_size as u32).to_le_bytes());
        out.extend_from_slice(&(central_offset as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        assert!(central_end <= out.len());
        out
    }

    #[test]
    fn zip_extraction_supports_stored_and_deflated_entries_and_rejects_links() {
        let directory =
            std::env::temp_dir().join(format!("morrow-runtime-zip-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let archive = zip_archive("morrowvm-windows-x86_64/morrowvm.exe", b"VM payload", 8);
        extract_archive(&archive, ArchiveFormat::Zip, &directory).unwrap();
        assert_eq!(
            std::fs::read(directory.join("morrowvm-windows-x86_64/morrowvm.exe")).unwrap(),
            b"VM payload"
        );
        let stored = zip_archive("morrowvm-windows-x86_64/README.md", b"hello", 0);
        extract_archive(&stored, ArchiveFormat::Zip, &directory.join("stored")).unwrap();
        assert!(directory
            .join("stored/morrowvm-windows-x86_64/README.md")
            .is_file());

        let traversal = zip_archive("../escaped.txt", b"bad", 0);
        let error = extract_archive(&traversal, ArchiveFormat::Zip, &directory).unwrap_err();
        assert!(error.contains("parent-directory"), "{error}");

        let mut symlink = zip_archive("link", b"/etc/passwd", 0);
        // Set the Unix symlink mode in the central entry's external attributes.
        let central = symlink
            .windows(4)
            .position(|window| window == b"PK\x01\x02")
            .unwrap();
        let attrs = (0o120777u32) << 16;
        symlink[central + 38..central + 42].copy_from_slice(&attrs.to_le_bytes());
        let error = extract_archive(&symlink, ArchiveFormat::Zip, &directory).unwrap_err();
        assert!(error.contains("symbolic link"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn corrupt_archives_and_gzip_are_rejected() {
        let directory = std::env::temp_dir().join(format!(
            "morrow-runtime-corrupt-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        assert!(extract_archive(b"not gzip", ArchiveFormat::TarGz, &directory).is_err());
        assert!(extract_archive(b"not zip", ArchiveFormat::Zip, &directory).is_err());
        let mut archive = zip_archive("morrowvm-windows-x86_64/morrowvm.exe", b"VM payload", 8);
        let last = archive.len() - 22;
        archive[last] ^= 0xff;
        assert!(extract_archive(&archive, ArchiveFormat::Zip, &directory).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }
}
