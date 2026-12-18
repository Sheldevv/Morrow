//! Registry client, CLI configuration and dependency fetching.
//!
//! A registry is either a directory of immutable `.mpk` files (the offline
//! local registry) or an HTTP(S) endpoint speaking the Morrow registry API.
//! Both resolve to the same `.mpk` bytes and the same manifest, so the
//! package rules do not depend on where a package came from.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use morrow_package::semver::{Version, VersionReq};
use morrow_package::{
    cache_stem, hex, resolve_request, sha256, DependencySpec, PackageId, PackageManifest,
    PackageReader, PackageSignature,
};
use serde::{Deserialize, Serialize};

pub const REGISTRY_ENV: &str = "MORROW_REGISTRY";
pub const TOKEN_ENV: &str = "MORROW_TOKEN";
const HTTP_TIMEOUT_SECONDS: u64 = 90;
/// Upper bound for a registry response body. Registry archives can be large
/// (`@morrow/raylib` is about 13 MB); ureq's default 10 MB limit rejects them.
const MAX_RESPONSE_BYTES: u64 = 256 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Configuration and platform paths
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RegistryAuth {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CliConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_registry: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub registries: BTreeMap<String, RegistryAuth>,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
}

/// The user data directory for Morrow: `MORROW_HOME`, or a platform-appropriate
/// location (`~/.local/share/morrow`, `~/Library/Application Support/morrow`,
/// `%APPDATA%\morrow`).
pub fn morrow_home() -> PathBuf {
    if let Some(value) = std::env::var_os("MORROW_HOME") {
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    if cfg!(target_os = "windows") {
        if let Some(value) = std::env::var_os("APPDATA") {
            return PathBuf::from(value).join("morrow");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home_dir() {
            return home.join("Library/Application Support/morrow");
        }
    } else {
        if let Some(value) = std::env::var_os("XDG_DATA_HOME") {
            if !value.is_empty() {
                return PathBuf::from(value).join("morrow");
            }
        }
        if let Some(home) = home_dir() {
            return home.join(".local/share/morrow");
        }
    }
    PathBuf::from(".morrow-home")
}

/// Shared package and git cache. With `MORROW_HOME` set, it is
/// `$MORROW_HOME/cache`; otherwise it follows the platform cache directory.
pub fn cache_root() -> PathBuf {
    if std::env::var_os("MORROW_HOME").is_some() {
        return morrow_home().join("cache");
    }
    if cfg!(target_os = "windows") {
        if let Some(value) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(value).join("morrow/cache");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = home_dir() {
            return home.join("Library/Caches/morrow");
        }
    } else {
        if let Some(value) = std::env::var_os("XDG_CACHE_HOME") {
            if !value.is_empty() {
                return PathBuf::from(value).join("morrow");
            }
        }
        if let Some(home) = home_dir() {
            return home.join(".cache/morrow");
        }
    }
    morrow_home().join("cache")
}

pub fn system_roots() -> Vec<PathBuf> {
    if let Some(value) = std::env::var_os("MORROW_SYSTEM_HOME") {
        if !value.is_empty() {
            return vec![PathBuf::from(value)];
        }
    }
    if cfg!(target_os = "windows") {
        let mut roots = Vec::new();
        if let Some(value) = std::env::var_os("ProgramData") {
            roots.push(PathBuf::from(value).join("morrow"));
        }
        return roots;
    }
    vec![
        PathBuf::from("/usr/local/share/morrow"),
        PathBuf::from("/usr/share/morrow"),
    ]
}

pub fn config_path() -> PathBuf {
    morrow_home().join("config.toml")
}

pub fn load_config() -> CliConfig {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_default(),
        Err(_) => CliConfig::default(),
    }
}

pub fn save_config(config: &CliConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create `{}`: {error}", parent.display()))?;
    }
    let text = toml::to_string_pretty(config).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("toml.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("cannot write `{}`: {error}", temporary.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("cannot replace `{}`: {error}", path.display()))?;
    Ok(())
}

pub fn normalize_registry_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

/// Token precedence: explicit flag, `MORROW_TOKEN`, saved token for the URL.
pub fn token_for(registry_url: &str, explicit: Option<&str>) -> Option<String> {
    if let Some(token) = explicit {
        if !token.trim().is_empty() {
            return Some(token.trim().to_string());
        }
    }
    if let Ok(token) = std::env::var(TOKEN_ENV) {
        if !token.trim().is_empty() {
            return Some(token.trim().to_string());
        }
    }
    let config = load_config();
    config
        .registries
        .get(&normalize_registry_url(registry_url))
        .and_then(|auth| auth.token.clone())
}

pub fn remember_login(registry_url: &str, token: &str, username: &str) -> Result<(), String> {
    let url = normalize_registry_url(registry_url);
    let mut config = load_config();
    if config.default_registry.is_none() {
        config.default_registry = Some(url.clone());
    }
    config.registries.insert(
        url,
        RegistryAuth {
            token: Some(token.to_string()),
            username: Some(username.to_string()),
        },
    );
    save_config(&config)
}

pub fn forget_login(registry_url: &str) -> Result<(), String> {
    let url = normalize_registry_url(registry_url);
    let mut config = load_config();
    config.registries.remove(&url);
    if config.default_registry.as_deref() == Some(url.as_str()) {
        config.default_registry = None;
    }
    save_config(&config)
}

// ---------------------------------------------------------------------------
// HTTP
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json(&self) -> Result<serde_json::Value, String> {
        serde_json::from_slice(&self.body)
            .map_err(|error| format!("registry returned invalid JSON: {error}"))
    }

    /// Human-readable error from `{"error":{"message":...}}` or the raw body.
    pub fn error_message(&self) -> String {
        if let Ok(value) = self.json() {
            if let Some(message) = value
                .get("error")
                .and_then(|error| error.get("message"))
                .and_then(|message| message.as_str())
            {
                return message.to_string();
            }
            if let Some(message) = value.get("message").and_then(|message| message.as_str()) {
                return message.to_string();
            }
        }
        let text = self.text();
        let text = text.trim();
        if text.is_empty() {
            format!("registry request failed with status {}", self.status)
        } else {
            format!(
                "registry request failed with status {}: {text}",
                self.status
            )
        }
    }

    pub fn require_success(&self) -> Result<(), String> {
        if (200..300).contains(&self.status) {
            Ok(())
        } else {
            Err(self.error_message())
        }
    }
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECONDS)))
        .user_agent(concat!("morrow/", env!("CARGO_PKG_VERSION")))
        .build();
    config.into()
}

fn apply_headers<B>(
    mut request: ureq::RequestBuilder<B>,
    token: Option<&str>,
    headers: &[(&str, &str)],
) -> ureq::RequestBuilder<B> {
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request
}

pub fn http_request(
    method: &str,
    url: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<HttpResponse, String> {
    let agent = agent();
    let response = match method {
        "GET" => apply_headers(agent.get(url), token, headers).call(),
        "HEAD" => apply_headers(agent.head(url), token, headers).call(),
        "DELETE" => apply_headers(agent.delete(url), token, headers).call(),
        "POST" => {
            let request = apply_headers(agent.post(url), token, headers);
            match body {
                Some(bytes) => request.send(bytes),
                None => request.send_empty(),
            }
        }
        "PUT" => {
            let request = apply_headers(agent.put(url), token, headers);
            match body {
                Some(bytes) => request.send(bytes),
                None => request.send_empty(),
            }
        }
        "PATCH" => {
            let request = apply_headers(agent.patch(url), token, headers);
            match body {
                Some(bytes) => request.send(bytes),
                None => request.send_empty(),
            }
        }
        other => return Err(format!("unsupported HTTP method `{other}`")),
    }
    .map_err(|error| format!("cannot reach registry `{url}`: {error}"))?;
    let status = response.status().as_u16();
    let mut map = BTreeMap::new();
    for (name, value) in response.headers() {
        if let Ok(value) = value.to_str() {
            map.insert(name.as_str().to_ascii_lowercase(), value.to_string());
        }
    }
    let mut response = response;
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_vec()
        .map_err(|error| format!("cannot read registry response: {error}"))?;
    Ok(HttpResponse {
        status,
        headers: map,
        body,
    })
}

fn encode_segment(text: &str) -> String {
    let mut output = String::new();
    for byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~' | b'+') {
            output.push(*byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn encode_query(text: &str) -> String {
    let mut output = String::new();
    for byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~') {
            output.push(*byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

#[derive(Clone, Debug)]
pub struct RemoteRegistry {
    pub url: String,
    pub token: Option<String>,
}

impl RemoteRegistry {
    pub fn new(url: &str, token: Option<String>) -> RemoteRegistry {
        RemoteRegistry {
            url: normalize_registry_url(url),
            token,
        }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse, String> {
        let url = format!("{}{}", self.url, path);
        http_request(method, &url, self.token.as_deref(), headers, body)
    }

    fn json_request(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<HttpResponse, String> {
        let encoded = body.map(|value| serde_json::to_vec(value).expect("JSON body"));
        let headers: &[(&str, &str)] = if encoded.is_some() {
            &[("Content-Type", "application/json")]
        } else {
            &[]
        };
        self.request(method, path, headers, encoded.as_deref())
    }

    #[allow(dead_code)]
    pub fn health(&self) -> Result<serde_json::Value, String> {
        let response = self.request("GET", "/api/v1/health", &[], None)?;
        response.require_success()?;
        response.json()
    }

    pub fn register(
        &self,
        username: &str,
        password: &str,
        email: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let mut body = serde_json::json!({ "username": username, "password": password });
        if let Some(email) = email {
            body["email"] = serde_json::Value::String(email.to_string());
        }
        let response = self.json_request("POST", "/api/v1/accounts", Some(&body))?;
        response.require_success()?;
        response.json()
    }

    pub fn login(&self, username: &str, password: &str) -> Result<serde_json::Value, String> {
        let body = serde_json::json!({ "username": username, "password": password });
        let response = self.json_request("POST", "/api/v1/login", Some(&body))?;
        response.require_success()?;
        response.json()
    }

    pub fn create_token(
        &self,
        username: &str,
        password: &str,
        label: &str,
    ) -> Result<serde_json::Value, String> {
        let body =
            serde_json::json!({ "username": username, "password": password, "label": label });
        let response = self.json_request("POST", "/api/v1/tokens", Some(&body))?;
        response.require_success()?;
        response.json()
    }

    pub fn me(&self) -> Result<serde_json::Value, String> {
        let response = self.request("GET", "/api/v1/me", &[], None)?;
        response.require_success()?;
        response.json()
    }

    #[allow(dead_code)]
    pub fn user(&self, username: &str) -> Result<serde_json::Value, String> {
        let response = self.request(
            "GET",
            &format!("/api/v1/users/{}", encode_segment(username)),
            &[],
            None,
        )?;
        response.require_success()?;
        response.json()
    }

    #[allow(dead_code)]
    pub fn update_profile(
        &self,
        display_name: Option<&str>,
        bio: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let mut body = serde_json::Map::new();
        if let Some(value) = display_name {
            body.insert(
                "display_name".into(),
                serde_json::Value::String(value.to_string()),
            );
        }
        if let Some(value) = bio {
            body.insert("bio".into(), serde_json::Value::String(value.to_string()));
        }
        let response = self.json_request(
            "PATCH",
            "/api/v1/me",
            Some(&serde_json::Value::Object(body)),
        )?;
        response.require_success()?;
        response.json()
    }

    pub fn search(
        &self,
        query: &str,
        kind: Option<&str>,
        category: Option<&str>,
        owner: Option<&str>,
        limit: Option<usize>,
    ) -> Result<serde_json::Value, String> {
        let mut params = Vec::new();
        if !query.is_empty() {
            params.push(format!("q={}", encode_query(query)));
        }
        if let Some(kind) = kind {
            params.push(format!("kind={}", encode_query(kind)));
        }
        if let Some(category) = category {
            params.push(format!("category={}", encode_query(category)));
        }
        if let Some(owner) = owner {
            params.push(format!("owner={}", encode_query(owner)));
        }
        if let Some(limit) = limit {
            params.push(format!("limit={limit}"));
        }
        let path = if params.is_empty() {
            "/api/v1/packages".to_string()
        } else {
            format!("/api/v1/packages?{}", params.join("&"))
        };
        let response = self.request("GET", &path, &[], None)?;
        response.require_success()?;
        response.json()
    }

    pub fn package(&self, name: &str) -> Result<serde_json::Value, String> {
        let response = self.request(
            "GET",
            &format!("/api/v1/packages/{}", encode_segment(name)),
            &[],
            None,
        )?;
        response.require_success()?;
        response.json()
    }

    /// Fetch package metadata, returning `None` only for a definite HTTP 404.
    /// Network and server errors stay errors so shorthand probing cannot hide
    /// them or fall back to a different package.
    pub fn package_optional(&self, name: &str) -> Result<Option<serde_json::Value>, String> {
        let response = self.request(
            "GET",
            &format!("/api/v1/packages/{}", encode_segment(name)),
            &[],
            None,
        )?;
        if response.status == 404 {
            return Ok(None);
        }
        response.require_success()?;
        response.json().map(Some)
    }

    pub fn version(&self, name: &str, version: &str) -> Result<serde_json::Value, String> {
        let response = self.request(
            "GET",
            &format!(
                "/api/v1/packages/{}/{}",
                encode_segment(name),
                encode_segment(version)
            ),
            &[],
            None,
        )?;
        response.require_success()?;
        response.json()
    }

    pub fn download(
        &self,
        name: &str,
        version: Option<&str>,
    ) -> Result<(Vec<u8>, BTreeMap<String, String>), String> {
        let path = match version {
            Some(version) => format!(
                "/api/v1/packages/{}/{}/download",
                encode_segment(name),
                encode_segment(version)
            ),
            None => format!("/api/v1/packages/{}/download", encode_segment(name)),
        };
        let response = self.request("GET", &path, &[], None)?;
        response.require_success()?;
        Ok((response.body, response.headers))
    }

    pub fn publish(
        &self,
        archive: &[u8],
        signature: Option<&PackageSignature>,
    ) -> Result<serde_json::Value, String> {
        let mut headers: Vec<(&str, &str)> = vec![("Content-Type", "application/octet-stream")];
        if let Some(signature) = signature {
            headers.push(("X-Morrow-Public-Key", signature.public_key.as_str()));
            headers.push(("X-Morrow-Signature", signature.signature.as_str()));
        }
        let response = self.request("POST", "/api/v1/packages", &headers, Some(archive))?;
        response.require_success()?;
        response.json()
    }

    pub fn yank(
        &self,
        name: &str,
        version: &str,
        reason: &str,
    ) -> Result<serde_json::Value, String> {
        let body = serde_json::json!({ "reason": reason });
        let response = self.json_request(
            "POST",
            &format!(
                "/api/v1/packages/{}/{}/yank",
                encode_segment(name),
                encode_segment(version)
            ),
            Some(&body),
        )?;
        response.require_success()?;
        response.json()
    }

    pub fn edit_owners(
        &self,
        name: &str,
        action: &str,
        user: &str,
    ) -> Result<serde_json::Value, String> {
        let body = serde_json::json!({ "action": action, "user": user });
        let response = self.json_request(
            "POST",
            &format!("/api/v1/packages/{}/owners", encode_segment(name)),
            Some(&body),
        )?;
        response.require_success()?;
        response.json()
    }

    pub fn report(
        &self,
        package: &str,
        version: Option<&str>,
        message: &str,
    ) -> Result<serde_json::Value, String> {
        let mut body = serde_json::json!({ "package": package, "message": message });
        if let Some(version) = version {
            body["version"] = serde_json::Value::String(version.to_string());
        }
        let response = self.json_request("POST", "/api/v1/reports", Some(&body))?;
        response.require_success()?;
        response.json()
    }
}

// ---------------------------------------------------------------------------
// Registry references and resolution
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryRef {
    Dir(PathBuf),
    Url(String),
}

#[allow(dead_code)]
impl RegistryRef {
    pub fn parse(text: &str) -> RegistryRef {
        let trimmed = text.trim();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            RegistryRef::Url(normalize_registry_url(trimmed))
        } else {
            RegistryRef::Dir(PathBuf::from(trimmed))
        }
    }

    pub fn as_source(&self) -> String {
        match self {
            RegistryRef::Dir(path) => {
                let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
                format!("registry+{}", canonical.display())
            }
            RegistryRef::Url(url) => format!("registry+{url}"),
        }
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, RegistryRef::Url(_))
    }

    pub fn remote(&self, explicit_token: Option<&str>) -> Option<RemoteRegistry> {
        match self {
            RegistryRef::Url(url) => Some(RemoteRegistry::new(url, token_for(url, explicit_token))),
            RegistryRef::Dir(_) => None,
        }
    }
}

/// The registry a command should use: explicit flag, dependency/registry
/// setting, `MORROW_REGISTRY`, then the configured default.
pub fn resolve_registry(flag: Option<&str>, spec_registry: Option<&str>) -> Option<RegistryRef> {
    let raw = flag
        .map(str::to_string)
        .or_else(|| spec_registry.map(str::to_string))
        .or_else(|| {
            std::env::var(REGISTRY_ENV)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .or_else(|| {
            std::env::var("MORROW_REGISTRY_URL")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .or_else(|| load_config().default_registry)?;
    Some(RegistryRef::parse(&raw))
}

pub fn archive_sha256(bytes: &[u8]) -> String {
    hex(&sha256(bytes))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyLock {
    pub version: String,
    pub sha256: String,
    pub source: String,
    pub commit: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ResolvedPackage {
    pub bytes: Vec<u8>,
    pub manifest: PackageManifest,
    pub version: String,
    pub sha256: String,
    pub source: String,
    pub commit: Option<String>,
}

fn parse_reader(
    bytes: Vec<u8>,
    name: &str,
    requirement: Option<&str>,
) -> Result<(PackageManifest, String, Version), String> {
    let reader = PackageReader::from_bytes(bytes)
        .map_err(|error| format!("dependency `{name}` is not a valid package: {error}"))?;
    reader
        .validate()
        .map_err(|error| format!("dependency `{name}` failed verification: {error}"))?;
    let manifest = reader.manifest().clone();
    if manifest.package.name != name {
        return Err(format!(
            "dependency `{name}` resolves to package `{}`",
            manifest.package.name
        ));
    }
    let version = Version::parse(&manifest.package.version).map_err(|error| {
        format!(
            "dependency `{name}` has an invalid version `{}`: {error}",
            manifest.package.version
        )
    })?;
    if let Some(requirement) = requirement {
        let req = VersionReq::parse(requirement).map_err(|error| {
            format!("dependency `{name}` has an invalid version requirement: {error}")
        })?;
        if !req.matches(&version) {
            return Err(format!(
                "dependency `{name}` version {} does not satisfy `{requirement}`",
                manifest.package.version
            ));
        }
    }
    let version_text = manifest.package.version.clone();
    Ok((manifest, version_text, version))
}

fn check_locked_hash(
    name: &str,
    sha256_hex: &str,
    locked: Option<&DependencyLock>,
) -> Result<(), String> {
    if let Some(locked) = locked {
        if !locked.sha256.is_empty() && locked.sha256 != sha256_hex {
            return Err(format!(
                "locked package `{name}` {} has a different hash than the downloaded archive; remove the lock entry or run `morrow update`",
                locked.version
            ));
        }
    }
    Ok(())
}

/// Whether a local registry directory contains any package with this
/// canonical identity.
pub fn dir_package_exists(registry: &Path, canonical: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(registry) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
            continue;
        }
        let Ok(reader) = PackageReader::open(&path) else {
            continue;
        };
        if reader.manifest().package.name == canonical {
            return true;
        }
    }
    false
}

/// Resolve a request using the official namespace shorthand rules against a
/// local registry directory.
pub fn resolve_dir_request(registry: &Path, request: &str) -> Result<PackageId, String> {
    if !registry.is_dir() {
        return Err(format!(
            "registry `{}` is not a directory or an http(s) URL",
            registry.display()
        ));
    }
    resolve_request(request, |canonical| dir_package_exists(registry, canonical))
        .map_err(|error| error.to_string())
}

/// Resolve a request against a remote registry. Only definite 404 responses
/// count as missing; transport errors and server failures are reported.
pub fn resolve_remote_request(
    remote: &RemoteRegistry,
    request: &str,
) -> Result<(PackageId, serde_json::Value), String> {
    let mut lookup_error: Option<String> = None;
    let mut details: BTreeMap<String, Option<serde_json::Value>> = BTreeMap::new();
    let resolved = resolve_request(request, |canonical| {
        if let Some(found) = details.get(canonical) {
            return found.is_some();
        }
        match remote.package_optional(canonical) {
            Ok(found) => {
                let exists = found.is_some();
                details.insert(canonical.to_string(), found);
                exists
            }
            Err(error) => {
                if lookup_error.is_none() {
                    lookup_error = Some(error);
                }
                false
            }
        }
    });
    if let Some(error) = lookup_error {
        return Err(error);
    }
    let id = resolved.map_err(|error| error.to_string())?;
    let detail = details
        .remove(&id.canonical())
        .flatten()
        .ok_or_else(|| format!("registry returned no metadata for `{}`", id.canonical()))?;
    Ok((id, detail))
}

/// Find the best matching `.mpk` in a local registry directory after
/// resolving official namespace shorthand.
pub fn find_dir_package(
    registry: &Path,
    name: &str,
    requirement: Option<&str>,
) -> Result<ResolvedPackage, String> {
    let id = resolve_dir_request(registry, name)?;
    find_dir_package_exact(registry, &id.canonical(), requirement)
}

/// Find the best matching `.mpk` for an already-resolved canonical identity.
/// This never rewrites the identity, so a locked legacy name cannot be
/// switched to an official package that was added later.
pub fn find_dir_package_exact(
    registry: &Path,
    name: &str,
    requirement: Option<&str>,
) -> Result<ResolvedPackage, String> {
    if !registry.is_dir() {
        return Err(format!(
            "registry `{}` is not a directory or an http(s) URL",
            registry.display()
        ));
    }
    let req = match requirement {
        Some(text) => Some(VersionReq::parse(text).map_err(|error| error.to_string())?),
        None => None,
    };
    let mut candidates: Vec<(Version, PathBuf, Vec<u8>, PackageManifest)> = Vec::new();
    for entry in std::fs::read_dir(registry)
        .map_err(|error| format!("cannot read registry `{}`: {error}", registry.display()))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(reader) = PackageReader::from_bytes(bytes.clone()) else {
            continue;
        };
        let manifest = reader.manifest().clone();
        if manifest.package.name != name {
            continue;
        }
        let Ok(version) = Version::parse(&manifest.package.version) else {
            continue;
        };
        let matches = match &req {
            Some(req) => req.matches(&version),
            None => true,
        };
        if matches {
            candidates.push((version, path, bytes, manifest));
        }
    }
    if candidates.is_empty() {
        return Err(format!(
            "no package `{name}` matches {} in `{}`",
            requirement.unwrap_or("any version"),
            registry.display()
        ));
    }
    // Prefer a stable release over a pre-release when no requirement asks for one.
    candidates.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.0.is_prerelease().cmp(&right.0.is_prerelease()))
    });
    let (version, _path, bytes, manifest) = candidates.pop().expect("candidate exists");
    let sha256_hex = archive_sha256(&bytes);
    Ok(ResolvedPackage {
        bytes,
        manifest,
        version: version.to_string(),
        sha256: sha256_hex,
        source: format!("registry+{}", registry.display()),
        commit: None,
    })
}

pub(crate) fn pick_remote_version(
    detail: &serde_json::Value,
    name: &str,
    requirement: Option<&str>,
    pinned: Option<&str>,
) -> Result<String, String> {
    if let Some(pinned) = pinned {
        return Ok(pinned.to_string());
    }
    let req = match requirement {
        Some(text) => Some(VersionReq::parse(text).map_err(|error| error.to_string())?),
        None => None,
    };
    let versions = detail
        .get("all_versions")
        .and_then(|value| value.as_array())
        .ok_or_else(|| format!("registry returned no versions for `{name}`"))?;
    let mut candidates: Vec<(Version, bool)> = Vec::new();
    for entry in versions {
        let Some(text) = entry.get("version").and_then(|value| value.as_str()) else {
            continue;
        };
        let Ok(version) = Version::parse(text) else {
            continue;
        };
        let yanked = entry
            .get("yanked")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if yanked {
            continue;
        }
        let matches = match &req {
            Some(req) => req.matches(&version),
            None => !version.is_prerelease(),
        };
        if matches {
            candidates.push((version, false));
        }
    }
    if candidates.is_empty() && req.is_none() {
        // No stable release exists; allow a pre-release if that is all there is.
        for entry in versions {
            if let Some(text) = entry.get("version").and_then(|value| value.as_str()) {
                if let Ok(version) = Version::parse(text) {
                    let yanked = entry
                        .get("yanked")
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false);
                    if !yanked {
                        candidates.push((version, true));
                    }
                }
            }
        }
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0));
    candidates
        .pop()
        .map(|(version, _)| version.to_string())
        .ok_or_else(|| {
            format!(
                "no version of `{name}` matches {} in the registry",
                requirement.unwrap_or("the latest stable release")
            )
        })
}

fn cached_project_package(project: &Path, name: &str) -> Option<Vec<u8>> {
    let path = project
        .join(".morrow/packages")
        .join(format!("{}.mpk", cache_stem(name)));
    std::fs::read(path).ok()
}

fn cached_global_package(name: &str, version: &str) -> Option<Vec<u8>> {
    let path = cache_root()
        .join("packages")
        .join(format!("{}-{}.mpk", cache_stem(name), version));
    std::fs::read(path).ok()
}

/// Resolve a registry dependency from a directory or over HTTP(S).
///
/// `locked` pins the exact version and checksum. `offline` forbids network
/// access and reads only the project cache and the shared cache.
pub fn resolve_registry_dependency(
    registry: &RegistryRef,
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    offline: bool,
) -> Result<ResolvedPackage, String> {
    resolve_registry_dependency_with(registry, project, name, spec, locked, offline, true)
}

/// Resolve a dependency whose canonical identity was already selected. No
/// shorthand probing or identity rewriting happens here.
pub fn resolve_registry_dependency_exact(
    registry: &RegistryRef,
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    offline: bool,
) -> Result<ResolvedPackage, String> {
    resolve_registry_dependency_with(registry, project, name, spec, locked, offline, false)
}

fn resolve_registry_dependency_with(
    registry: &RegistryRef,
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    offline: bool,
    resolve_shorthand: bool,
) -> Result<ResolvedPackage, String> {
    let requirement = spec.version.as_deref();
    let pinned = locked.map(|entry| entry.version.as_str());
    match registry {
        RegistryRef::Dir(path) => {
            let resolved = if resolve_shorthand {
                find_dir_package(path, name, requirement)?
            } else {
                find_dir_package_exact(path, name, requirement)?
            };
            check_locked_hash(name, &resolved.sha256, locked)?;
            Ok(resolved)
        }
        RegistryRef::Url(url) => {
            let source = format!("registry+{}", normalize_registry_url(url));
            if offline {
                let mut bytes = None;
                if let Some(locked) = locked {
                    bytes = cached_global_package(name, &locked.version)
                        .or_else(|| cached_project_package(project, name));
                }
                let bytes = match bytes {
                    Some(bytes) => bytes,
                    None => cached_project_package(project, name).ok_or_else(|| {
                        format!(
                            "offline: `{name}` is not in the cache; run `morrow install` without --offline first"
                        )
                    })?,
                };
                let sha256_hex = archive_sha256(&bytes);
                let (manifest, version, _) = parse_reader(bytes.clone(), name, requirement)?;
                if let Some(locked) = locked {
                    if locked.version != version {
                        return Err(format!(
                            "offline cache has `{name}` {version}, but morrow.lock pins {}",
                            locked.version
                        ));
                    }
                }
                check_locked_hash(name, &sha256_hex, locked)?;
                return Ok(ResolvedPackage {
                    bytes,
                    manifest,
                    version,
                    sha256: sha256_hex,
                    source,
                    commit: None,
                });
            }
            let remote = RemoteRegistry::new(url, None);
            let (canonical, detail) = if resolve_shorthand {
                let (resolved_id, detail) = resolve_remote_request(&remote, name)?;
                (resolved_id.canonical(), detail)
            } else {
                (name.to_string(), remote.package(name)?)
            };
            let name = canonical.as_str();
            let version = pick_remote_version(&detail, name, requirement, pinned)?;
            let (bytes, headers) = remote.download(name, Some(&version))?;
            let sha256_hex = archive_sha256(&bytes);
            if let Some(header) = headers.get("x-checksum-sha256") {
                if header != &sha256_hex {
                    return Err(format!(
                        "downloaded archive for `{name}` {version} does not match the registry checksum"
                    ));
                }
            }
            check_locked_hash(name, &sha256_hex, locked)?;
            let (manifest, parsed_version, _) =
                parse_reader(bytes.clone(), name, Some(&format!("={version}")))?;
            // Store in the shared cache keyed by name and version.
            let cache = cache_root().join("packages");
            if let Err(error) = std::fs::create_dir_all(&cache) {
                return Err(format!("cannot create package cache: {error}"));
            }
            let cache_path = cache.join(format!("{}-{}.mpk", cache_stem(name), parsed_version));
            if cache_path.exists() {
                let _ = std::fs::remove_file(&cache_path);
            }
            let _ = std::fs::write(&cache_path, &bytes);
            Ok(ResolvedPackage {
                bytes,
                manifest,
                version: parsed_version,
                sha256: sha256_hex,
                source,
                commit: None,
            })
        }
    }
}

fn run_git(directory: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(arguments)
        .output()
        .map_err(|error| format!("cannot run git: {error}; install git to use git dependencies"))?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Resolve a git dependency. The repository is cloned once into the shared
/// cache; the commit is pinned in `morrow.lock`, so later installs check out
/// the same tree even when the branch moves.
pub fn resolve_git_dependency(
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    offline: bool,
) -> Result<ResolvedPackage, String> {
    let url = spec
        .git
        .as_deref()
        .ok_or_else(|| format!("dependency `{name}` has no git URL"))?;
    let key = &archive_sha256(url.as_bytes())[..16];
    let checkout = cache_root().join("git").join(key);
    let fresh = checkout.join(".git").is_dir();
    if !fresh {
        if offline {
            return Err(format!(
                "offline: `{name}` from `{url}` is not in the git cache"
            ));
        }
        if let Some(parent) = checkout.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create git cache: {error}"))?;
        }
        let output = std::process::Command::new("git")
            .args(["clone", "--quiet"])
            .arg(url)
            .arg(&checkout)
            .output()
            .map_err(|error| {
                format!("cannot run git: {error}; install git to use git dependencies")
            })?;
        if !output.status.success() {
            let _ = std::fs::remove_dir_all(&checkout);
            return Err(format!(
                "git clone `{url}` failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
    } else if !offline {
        // Refresh refs so branch and tag dependencies see new commits.
        let _ = run_git(&checkout, &["fetch", "--quiet", "--tags", "origin"]);
    }
    let locked_commit = locked.and_then(|entry| entry.commit.as_deref());
    let locked_available = match locked_commit {
        Some(commit) => run_git(
            &checkout,
            &["cat-file", "-e", &format!("{commit}^{{commit}}")],
        )
        .is_ok(),
        None => false,
    };
    let commit = if locked_available {
        locked_commit.expect("checked").to_string()
    } else {
        let target = if let Some(rev) = &spec.rev {
            rev.clone()
        } else if let Some(tag) = &spec.tag {
            format!("refs/tags/{tag}")
        } else if let Some(branch) = &spec.branch {
            format!("origin/{branch}")
        } else {
            "HEAD".to_string()
        };
        let candidate = format!("{target}^{{commit}}");
        run_git(&checkout, &["rev-parse", "--verify", &candidate])
            .map_err(|_| format!("git dependency `{name}`: cannot resolve `{target}` in `{url}`"))?
    };
    run_git(&checkout, &["checkout", "--quiet", "--detach", &commit])?;
    let manifest_path = checkout.join("morrow.toml");
    if !manifest_path.is_file() {
        return Err(format!(
            "git dependency `{name}` from `{url}` has no morrow.toml at its root"
        ));
    }
    let manifest = PackageManifest::load(&manifest_path)
        .map_err(|error| format!("git dependency `{name}`: {error}"))?;
    if manifest.package.name != name {
        return Err(format!(
            "git dependency `{name}` contains package `{}`",
            manifest.package.name
        ));
    }
    let version = Version::parse(&manifest.package.version)
        .map_err(|error| format!("git dependency `{name}`: {error}"))?;
    if let Some(requirement) = spec.version.as_deref() {
        let req = VersionReq::parse(requirement).map_err(|error| error.to_string())?;
        if !req.matches(&version) {
            return Err(format!(
                "git dependency `{name}` version {} does not satisfy `{requirement}`",
                manifest.package.version
            ));
        }
    }
    let key_name: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();
    let temporary = std::env::temp_dir().join(format!(
        "morrow-git-dep-{}-{key_name}-{}.mpk",
        std::process::id(),
        commit
    ));
    let _ = std::fs::remove_file(&temporary);
    let mut seen = std::collections::BTreeSet::new();
    let built =
        crate::ecosystem::build_project_package(&checkout, Some(&temporary), false, 0, &mut seen);
    let bytes = match built {
        Ok((path, _)) => std::fs::read(&path)
            .map_err(|error| format!("cannot read built package `{}`: {error}", path.display())),
        Err(error) => Err(format!("cannot package git dependency `{name}`: {error}")),
    };
    let _ = std::fs::remove_file(&temporary);
    let bytes = bytes?;
    let sha256_hex = archive_sha256(&bytes);
    let (manifest, version, _) = parse_reader(bytes.clone(), name, spec.version.as_deref())?;
    let _ = project;
    Ok(ResolvedPackage {
        bytes,
        manifest,
        version,
        sha256: sha256_hex,
        source: format!("git+{url}"),
        commit: Some(commit),
    })
}

/// Resolve a dependency that uses git or a registry (not a path).
pub fn resolve_remote_dependency(
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    registry_flag: Option<&str>,
    offline: bool,
) -> Result<ResolvedPackage, String> {
    if spec.git.is_some() {
        return resolve_git_dependency(project, name, spec, locked, offline);
    }
    let registry = resolve_registry(registry_flag, spec.registry.as_deref()).ok_or_else(|| {
        format!(
            "dependency `{name}` has no registry configured; use `--registry URL|DIR`, set MORROW_REGISTRY, or run `morrow login --registry URL --token TOKEN`"
        )
    })?;
    resolve_registry_dependency(&registry, project, name, spec, locked, offline)
}

/// Resolve a git or registry dependency whose canonical identity was already
/// selected by the installer.
pub fn resolve_remote_dependency_exact(
    project: &Path,
    name: &str,
    spec: &DependencySpec,
    locked: Option<&DependencyLock>,
    registry_flag: Option<&str>,
    offline: bool,
) -> Result<ResolvedPackage, String> {
    if spec.git.is_some() {
        return resolve_git_dependency(project, name, spec, locked, offline);
    }
    let registry = resolve_registry(registry_flag, spec.registry.as_deref()).ok_or_else(|| {
        format!(
            "dependency `{name}` has no registry configured; use `--registry URL|DIR`, set MORROW_REGISTRY, or run `morrow login --registry URL --token TOKEN`"
        )
    })?;
    resolve_registry_dependency_exact(&registry, project, name, spec, locked, offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_in_morrow_home() {
        let directory =
            std::env::temp_dir().join(format!("morrow-registry-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::env::set_var("MORROW_HOME", &directory);
        let mut config = CliConfig::default();
        config.default_registry = Some("http://127.0.0.1:8787".into());
        config.registries.insert(
            "http://127.0.0.1:8787".into(),
            RegistryAuth {
                token: Some("morrow_secret".into()),
                username: Some("alice".into()),
            },
        );
        save_config(&config).unwrap();
        let loaded = load_config();
        assert_eq!(
            loaded.default_registry.as_deref(),
            Some("http://127.0.0.1:8787")
        );
        assert_eq!(
            loaded.registries["http://127.0.0.1:8787"].token.as_deref(),
            Some("morrow_secret")
        );
        assert_eq!(
            token_for("http://127.0.0.1:8787/", None).as_deref(),
            Some("morrow_secret")
        );
        assert_eq!(morrow_home(), directory);
        std::env::remove_var("MORROW_HOME");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn registry_refs_distinguish_directories_and_urls() {
        assert!(
            matches!(RegistryRef::parse("http://localhost:8787/"), RegistryRef::Url(url) if url == "http://localhost:8787")
        );
        assert!(
            matches!(RegistryRef::parse("./registry"), RegistryRef::Dir(path) if path == Path::new("./registry"))
        );
        assert!(matches!(
            RegistryRef::parse("https://registry.example.com"),
            RegistryRef::Url(_)
        ));
    }

    #[test]
    fn http_errors_are_read_from_the_json_envelope() {
        let response = HttpResponse {
            status: 409,
            headers: BTreeMap::new(),
            body: br#"{"error":{"code":"conflict","message":"already published"}}"#.to_vec(),
        };
        assert_eq!(response.error_message(), "already published");
        assert!(response.require_success().is_err());
    }
}
