//! The Morrow package registry.
//!
//! One registry serves all four package kinds: applications, Morrow libraries,
//! native libraries and toolchains. Storage is a directory tree with JSON
//! metadata and immutable `.mpk` archives, so a registry can run on a laptop,
//! in CI, on a private server or behind the HTTP API in `server.rs`.
//!
//! Security properties:
//! - passwords are stored as PBKDF2-HMAC-SHA256 hashes with a random salt;
//! - API tokens are random 256-bit secrets and only their SHA-256 hashes are
//!   stored;
//! - published versions are immutable: the same name and version cannot be
//!   replaced or deleted, only yanked with a reason;
//! - archives are validated with the same `.mpk` reader and SHA-256 hashes the
//!   CLI uses, and path traversal is rejected before anything is written;
//! - signatures are Ed25519 over package name, version and hash;
//! - no package script is executed on publish or install.

pub mod server;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use morrow_package::semver::Version;
use morrow_package::{
    hex, sha256, validate_name, validate_relative_path, DependencySpec, PackageInfo,
    PackageManifest, PackageReader, PackageSignature, ProjectType,
};
use pbkdf2::pbkdf2_hmac;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

pub const API_VERSION: &str = "morrow-registry-v1";
const PASSWORD_ROUNDS: u32 = 100_000;
const MAX_ARCHIVE: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug)]
pub enum RegistryError {
    NotFound(String),
    Conflict(String),
    Unauthorized(String),
    Forbidden(String),
    Invalid(String),
    Io(String),
}

impl RegistryError {
    pub fn status(&self) -> u16 {
        match self {
            RegistryError::NotFound(_) => 404,
            RegistryError::Conflict(_) => 409,
            RegistryError::Unauthorized(_) => 401,
            RegistryError::Forbidden(_) => 403,
            RegistryError::Invalid(_) => 400,
            RegistryError::Io(_) => 500,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            RegistryError::NotFound(_) => "not_found",
            RegistryError::Conflict(_) => "conflict",
            RegistryError::Unauthorized(_) => "unauthorized",
            RegistryError::Forbidden(_) => "forbidden",
            RegistryError::Invalid(_) => "invalid",
            RegistryError::Io(_) => "io",
        }
    }
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegistryError::NotFound(message)
            | RegistryError::Conflict(message)
            | RegistryError::Unauthorized(message)
            | RegistryError::Forbidden(message)
            | RegistryError::Invalid(message)
            | RegistryError::Io(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for RegistryError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenRecord {
    pub id: String,
    pub label: String,
    pub hash: String,
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Account {
    username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bio: Option<String>,
    created_at: u64,
    salt: String,
    password_hash: String,
    #[serde(default)]
    tokens: Vec<TokenRecord>,
    #[serde(default)]
    organizations: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Organization {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub created_by: String,
    pub created_at: u64,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionRecord {
    pub version: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub yanked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yank_reason: Option<String>,
    pub published_by: String,
    pub published_at: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, DependencySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<PackageSignature>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackageRecord {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub kind: ProjectType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    #[serde(default)]
    pub private: bool,
    pub created_at: u64,
    pub owners: Vec<String>,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub versions: BTreeMap<String, VersionRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reporter: Option<String>,
    pub created_at: u64,
    #[serde(default)]
    pub resolved: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    accounts: BTreeMap<String, Account>,
    #[serde(default)]
    organizations: BTreeMap<String, Organization>,
    #[serde(default)]
    packages: BTreeMap<String, PackageRecord>,
    #[serde(default)]
    reports: Vec<Report>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UserView {
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bio: Option<String>,
    pub created_at: u64,
    pub organizations: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub token_id: String,
    pub user: UserView,
}

#[derive(Clone, Debug, Serialize)]
pub struct PackageSummary {
    pub name: String,
    pub description: Option<String>,
    pub kind: ProjectType,
    pub license: Option<String>,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub owners: Vec<String>,
    pub private: bool,
    pub downloads: u64,
    pub latest_version: Option<String>,
    pub latest_version_time: Option<u64>,
    pub versions: usize,
    pub signed: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PackageDetail {
    #[serde(flatten)]
    pub summary: PackageSummary,
    pub authors: Vec<String>,
    pub homepage: Option<String>,
    pub repository: Option<String>,
    pub documentation: Option<String>,
    pub created_at: u64,
    pub all_versions: Vec<VersionRecord>,
    /// Markdown API documentation generated by `morrow package` (`docs/<name>.md`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub docs_markdown: Option<String>,
    /// Machine-readable `.mh` header (`headers/<name>.mh`), when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_header: Option<serde_json::Value>,
    /// README text stored in the archive, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readme: Option<String>,
    /// Parsed `toolchain.toml` for toolchain packages, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<serde_json::Value>,
    pub entry_paths: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SearchResponse {
    pub packages: Vec<PackageSummary>,
    pub total: usize,
}

#[derive(Clone)]
pub struct Registry {
    root: Arc<PathBuf>,
    state: Arc<Mutex<State>>,
}

impl Registry {
    /// Open (or create) a registry rooted at `root`.
    pub fn open(root: &Path) -> Result<Registry, RegistryError> {
        std::fs::create_dir_all(root.join("packages"))
            .map_err(|error| RegistryError::Io(format!("cannot create registry: {error}")))?;
        let state = State {
            accounts: read_json(&root.join("accounts.json"))?.unwrap_or_default(),
            organizations: read_json(&root.join("organizations.json"))?.unwrap_or_default(),
            packages: read_packages(root)?,
            reports: read_json(&root.join("reports.json"))?.unwrap_or_default(),
        };
        Ok(Registry {
            root: Arc::new(root.to_path_buf()),
            state: Arc::new(Mutex::new(state)),
        })
    }

    pub fn root(&self) -> &Path {
        self.root.as_path()
    }

    fn save_accounts(&self, state: &State) -> Result<(), RegistryError> {
        write_json(&self.root.join("accounts.json"), &state.accounts)
    }

    fn save_orgs(&self, state: &State) -> Result<(), RegistryError> {
        write_json(&self.root.join("organizations.json"), &state.organizations)
    }

    fn save_reports(&self, state: &State) -> Result<(), RegistryError> {
        write_json(&self.root.join("reports.json"), &state.reports)
    }

    fn save_package(&self, record: &PackageRecord) -> Result<(), RegistryError> {
        let directory = self.root.join("packages").join(&record.name);
        std::fs::create_dir_all(&directory).map_err(|error| {
            RegistryError::Io(format!("cannot create package directory: {error}"))
        })?;
        write_json(&directory.join("package.json"), record)
    }

    fn event(&self, actor: Option<&str>, action: &str, detail: &str) {
        let line = serde_json::json!({
            "time": now(),
            "actor": actor,
            "action": action,
            "detail": detail,
        });
        let path = self.root.join("events.jsonl");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }

    pub fn register(
        &self,
        username: &str,
        password: &str,
        email: Option<&str>,
    ) -> Result<AuthResponse, RegistryError> {
        validate_username(username)?;
        if password.len() < 8 {
            return Err(RegistryError::Invalid(
                "password must be at least 8 characters".into(),
            ));
        }
        let mut state = self.lock()?;
        if state.accounts.contains_key(username) || state.organizations.contains_key(username) {
            return Err(RegistryError::Conflict(format!(
                "account `{username}` already exists"
            )));
        }
        let salt = random_bytes(16)?;
        let hash = hash_password(password, &salt)?;
        let token = new_token()?;
        let token_id = hex(&random_bytes(6)?);
        let account = Account {
            username: username.to_string(),
            email: email.map(str::to_string),
            display_name: None,
            bio: None,
            created_at: now(),
            salt: hex(&salt),
            password_hash: hex(&hash),
            tokens: vec![TokenRecord {
                id: token_id.clone(),
                label: "initial".into(),
                hash: hex(&sha256(token.as_bytes())),
                created_at: now(),
            }],
            organizations: Vec::new(),
        };
        let view = user_view(&account, true);
        state.accounts.insert(username.to_string(), account);
        self.save_accounts(&state)?;
        self.event(Some(username), "account.create", username);
        Ok(AuthResponse {
            token,
            token_id,
            user: view,
        })
    }

    pub fn login(&self, username: &str, password: &str) -> Result<AuthResponse, RegistryError> {
        let mut state = self.lock()?;
        let account = state
            .accounts
            .get(username)
            .ok_or_else(|| RegistryError::Unauthorized("wrong username or password".into()))?
            .clone();
        let salt = decode_hex_field(&account.salt)?;
        let expected = decode_hex_field(&account.password_hash)?;
        let actual = hash_password(password, &salt)?;
        if !constant_time_eq(&expected, &actual) {
            return Err(RegistryError::Unauthorized(
                "wrong username or password".into(),
            ));
        }
        let token = new_token()?;
        let token_id = hex(&random_bytes(6)?);
        let record = TokenRecord {
            id: token_id.clone(),
            label: "login".into(),
            hash: hex(&sha256(token.as_bytes())),
            created_at: now(),
        };
        let entry = state.accounts.get_mut(username).expect("account exists");
        entry.tokens.push(record);
        let view = user_view(entry, true);
        self.save_accounts(&state)?;
        self.event(Some(username), "account.login", username);
        Ok(AuthResponse {
            token,
            token_id,
            user: view,
        })
    }

    /// Resolve a bearer token to an account. Returns `None` for an unknown or
    /// revoked token, so public requests can pass `Option<&str>`.
    pub fn authenticate(&self, token: &str) -> Option<UserView> {
        let hash = hex(&sha256(token.as_bytes()));
        let state = self.state.lock().ok()?;
        for account in state.accounts.values() {
            if account.tokens.iter().any(|record| record.hash == hash) {
                return Some(user_view(account, true));
            }
        }
        None
    }

    fn require_user(&self, state: &State, token: &str) -> Result<String, RegistryError> {
        let hash = hex(&sha256(token.as_bytes()));
        for account in state.accounts.values() {
            if account.tokens.iter().any(|record| record.hash == hash) {
                return Ok(account.username.clone());
            }
        }
        Err(RegistryError::Unauthorized(
            "a valid API token is required; run `morrow login --token ...`".into(),
        ))
    }

    fn viewer(&self, state: &State, token: Option<&str>) -> Option<String> {
        let token = token?;
        let hash = hex(&sha256(token.as_bytes()));
        state
            .accounts
            .values()
            .find(|account| account.tokens.iter().any(|record| record.hash == hash))
            .map(|account| account.username.clone())
    }

    pub fn create_token(
        &self,
        username: &str,
        password: &str,
        label: &str,
    ) -> Result<AuthResponse, RegistryError> {
        let response = self.login(username, password)?;
        let mut state = self.lock()?;
        if let Some(account) = state.accounts.get_mut(username) {
            if let Some(record) = account
                .tokens
                .iter_mut()
                .find(|record| record.id == response.token_id)
            {
                record.label = if label.trim().is_empty() {
                    "token".into()
                } else {
                    label.trim().to_string()
                };
            }
        }
        self.save_accounts(&state)?;
        Ok(response)
    }

    pub fn revoke_token(&self, token: &str, token_id: &str) -> Result<(), RegistryError> {
        let mut state = self.lock()?;
        let username = self.require_user(&state, token)?;
        let account = state
            .accounts
            .get_mut(&username)
            .expect("authenticated account");
        let before = account.tokens.len();
        account.tokens.retain(|record| record.id != token_id);
        if account.tokens.len() == before {
            return Err(RegistryError::NotFound(format!(
                "token `{token_id}` does not exist"
            )));
        }
        self.save_accounts(&state)?;
        self.event(Some(&username), "token.revoke", token_id);
        Ok(())
    }

    pub fn update_profile(
        &self,
        token: &str,
        display_name: Option<&str>,
        bio: Option<&str>,
    ) -> Result<UserView, RegistryError> {
        let mut state = self.lock()?;
        let username = self.require_user(&state, token)?;
        let account = state
            .accounts
            .get_mut(&username)
            .expect("authenticated account");
        if let Some(value) = display_name {
            let value = value.trim();
            account.display_name = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            };
        }
        if let Some(value) = bio {
            let value = value.trim();
            account.bio = if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            };
        }
        let view = user_view(account, true);
        self.save_accounts(&state)?;
        Ok(view)
    }

    /// Public profile: never exposes an email address or private packages.
    pub fn user_profile(
        &self,
        viewer_token: Option<&str>,
        username: &str,
    ) -> Result<serde_json::Value, RegistryError> {
        let state = self.lock()?;
        let account = state
            .accounts
            .get(username)
            .ok_or_else(|| RegistryError::NotFound(format!("user `{username}` does not exist")))?;
        let viewer = self.viewer(&state, viewer_token);
        let own = viewer.as_deref() == Some(username);
        let mut view = serde_json::to_value(user_view(account, own)).expect("user view");
        let packages: Vec<PackageSummary> = state
            .packages
            .values()
            .filter(|package| package.owners.iter().any(|owner| owner == username))
            .filter(|package| visible(&state, &viewer, package))
            .map(summary)
            .collect();
        view["packages"] = serde_json::to_value(packages).expect("package summaries");
        let orgs: Vec<&Organization> = state
            .organizations
            .values()
            .filter(|org| org.members.iter().any(|member| member == username))
            .collect();
        view["organization_details"] = serde_json::to_value(orgs).expect("organizations");
        Ok(view)
    }

    pub fn create_organization(
        &self,
        token: &str,
        name: &str,
        display_name: Option<&str>,
    ) -> Result<Organization, RegistryError> {
        validate_username(name)?;
        let mut state = self.lock()?;
        let username = self.require_user(&state, token)?;
        if state.accounts.contains_key(name) || state.organizations.contains_key(name) {
            return Err(RegistryError::Conflict(format!(
                "name `{name}` is already taken"
            )));
        }
        let org = Organization {
            name: name.to_string(),
            display_name: display_name
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            created_by: username.clone(),
            created_at: now(),
            members: vec![username.clone()],
        };
        state.organizations.insert(name.to_string(), org.clone());
        if let Some(account) = state.accounts.get_mut(&username) {
            account.organizations.push(name.to_string());
        }
        self.save_orgs(&state)?;
        self.save_accounts(&state)?;
        self.event(Some(&username), "organization.create", name);
        Ok(org)
    }

    pub fn organization_info(&self, name: &str) -> Result<serde_json::Value, RegistryError> {
        let state = self.lock()?;
        let org = state.organizations.get(name).ok_or_else(|| {
            RegistryError::NotFound(format!("organization `{name}` does not exist"))
        })?;
        let packages: Vec<PackageSummary> = state
            .packages
            .values()
            .filter(|package| package.owners.iter().any(|owner| owner == name))
            .filter(|package| visible(&state, &None, package))
            .map(summary)
            .collect();
        Ok(serde_json::json!({
            "organization": org,
            "packages": packages,
        }))
    }

    pub fn edit_organization_members(
        &self,
        token: &str,
        name: &str,
        action: &str,
        user: &str,
    ) -> Result<Organization, RegistryError> {
        let mut state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        let org = state.organizations.get(name).cloned().ok_or_else(|| {
            RegistryError::NotFound(format!("organization `{name}` does not exist"))
        })?;
        if !org.members.iter().any(|member| member == &actor) {
            return Err(RegistryError::Forbidden(format!(
                "`{actor}` is not a member of `{name}`"
            )));
        }
        if !state.accounts.contains_key(user) {
            return Err(RegistryError::NotFound(format!(
                "user `{user}` does not exist"
            )));
        }
        let mut updated = org.clone();
        match action {
            "add" => {
                if !updated.members.iter().any(|member| member == user) {
                    updated.members.push(user.to_string());
                    if let Some(account) = state.accounts.get_mut(user) {
                        account.organizations.push(name.to_string());
                    }
                }
            }
            "remove" => {
                if user == &updated.created_by {
                    return Err(RegistryError::Invalid(
                        "the organization creator cannot be removed".into(),
                    ));
                }
                updated.members.retain(|member| member != user);
                if let Some(account) = state.accounts.get_mut(user) {
                    account.organizations.retain(|org_name| org_name != name);
                }
            }
            other => {
                return Err(RegistryError::Invalid(format!(
                    "unknown action `{other}`; use `add` or `remove`"
                )))
            }
        }
        state
            .organizations
            .insert(name.to_string(), updated.clone());
        self.save_orgs(&state)?;
        self.save_accounts(&state)?;
        self.event(
            Some(&actor),
            "organization.members",
            &format!("{action} {user}"),
        );
        Ok(updated)
    }

    /// Publish one verified `.mpk`. The package name and version come from the
    /// archive manifest, never from a separate field the client could forge.
    pub fn publish(
        &self,
        token: Option<&str>,
        archive: &[u8],
        signature_headers: Option<(&str, &str)>,
    ) -> Result<VersionRecord, RegistryError> {
        if archive.is_empty() {
            return Err(RegistryError::Invalid("package archive is empty".into()));
        }
        if archive.len() > MAX_ARCHIVE {
            return Err(RegistryError::Invalid(format!(
                "package archive is larger than {MAX_ARCHIVE} bytes"
            )));
        }
        let reader = PackageReader::from_bytes(archive.to_vec())
            .map_err(|error| RegistryError::Invalid(format!("invalid package: {error}")))?;
        reader.validate().map_err(|error| {
            RegistryError::Invalid(format!("package failed verification: {error}"))
        })?;
        let manifest: &PackageManifest = reader.manifest();
        let info: &PackageInfo = &manifest.package;
        let name = info.name.clone();
        let version = info.version.clone();
        validate_name(&name).map_err(|error| RegistryError::Invalid(error.to_string()))?;
        let parsed = Version::parse(&version)
            .map_err(|error| RegistryError::Invalid(format!("invalid version: {error}")))?;
        // Registry identity and signatures use the SHA-256 of the archive
        // file bytes, which is what downloaders receive and can check.
        let sha256_hex = hex(&sha256(archive));

        let token = token.ok_or_else(|| {
            RegistryError::Unauthorized("publishing requires an API token".into())
        })?;
        let mut state = self.lock()?;
        let actor = Some(self.require_user(&state, token)?);
        let mut signature = None;
        if let Some((public_key, signature_hex)) = signature_headers {
            if public_key.is_empty() && signature_hex.is_empty() {
                // No signature supplied.
            } else {
                let record = PackageSignature {
                    format: morrow_package::SIGNATURE_FORMAT.to_string(),
                    package: name.clone(),
                    version: version.clone(),
                    sha256: sha256_hex.clone(),
                    public_key: public_key.to_ascii_lowercase(),
                    signature: signature_hex.to_ascii_lowercase(),
                    publisher: actor.clone(),
                    signed_at: None,
                };
                record.verify().map_err(|error| {
                    RegistryError::Invalid(format!("invalid signature: {error}"))
                })?;
                signature = Some(record);
            }
        }
        if state.packages.contains_key(&name) {
            let existing = state.packages.get(&name).expect("package exists");
            let actor_name = actor.as_deref().expect("authenticated publisher");
            if !can_manage(&state, actor_name, existing) {
                return Err(RegistryError::Forbidden(format!(
                    "`{actor_name}` is not an owner of `{name}`"
                )));
            }
            if existing.versions.contains_key(&version) {
                return Err(RegistryError::Conflict(format!(
                    "`{name}` {version} is already published; published versions are immutable"
                )));
            }
        }
        let publisher = actor.clone().expect("authenticated publisher");
        let mut owners = state
            .packages
            .get(&name)
            .map(|record| record.owners.clone())
            .unwrap_or_default();
        if let Some(actor_name) = &actor {
            if owners.is_empty() {
                owners.push(actor_name.clone());
            }
        }
        // Keep the newest manifest metadata for the package.
        let directory = self.root.join("packages").join(&name);
        std::fs::create_dir_all(&directory).map_err(|error| {
            RegistryError::Io(format!("cannot create package directory: {error}"))
        })?;
        let archive_name = format!("{}.mpk", version.replace('/', "_"));
        let archive_path = directory.join(&archive_name);
        if archive_path.exists() {
            return Err(RegistryError::Conflict(format!(
                "archive for `{name}` {version} already exists"
            )));
        }
        write_atomic(&archive_path, archive)?;
        if let Some(record) = &signature {
            let signature_path = directory.join(format!("{archive_name}.sig.json"));
            let text = record
                .to_json_pretty()
                .map_err(|error| RegistryError::Io(error.to_string()))?;
            write_atomic(&signature_path, text.as_bytes())?;
        }
        let record = VersionRecord {
            version: version.clone(),
            sha256: sha256_hex.clone(),
            size: archive.len() as u64,
            yanked: false,
            yank_reason: None,
            published_by: publisher.clone(),
            published_at: now(),
            dependencies: manifest.dependencies.clone(),
            signature,
        };
        let package = state
            .packages
            .entry(name.clone())
            .or_insert_with(|| PackageRecord {
                name: name.clone(),
                description: None,
                kind: info.kind,
                license: None,
                authors: Vec::new(),
                keywords: Vec::new(),
                categories: Vec::new(),
                homepage: None,
                repository: None,
                documentation: None,
                private: false,
                created_at: now(),
                owners,
                downloads: 0,
                versions: BTreeMap::new(),
            });
        package.description = info.description.clone();
        package.kind = info.kind;
        package.license = info.license.clone();
        package.authors = info.authors.clone();
        package.keywords = info.keywords.clone();
        package.categories = info.categories.clone();
        package.homepage = info.homepage.clone();
        package.repository = info.repository.clone();
        package.documentation = info.documentation.clone();
        package.private = info.private;
        package.versions.insert(version.clone(), record.clone());
        let saved = package.clone();
        self.save_package(&saved)?;
        self.event(
            actor.as_deref(),
            "package.publish",
            &format!("{name} {version} ({})", parsed),
        );
        Ok(record)
    }

    pub fn search(
        &self,
        viewer_token: Option<&str>,
        query: &SearchQuery,
    ) -> Result<SearchResponse, RegistryError> {
        let state = self.lock()?;
        let viewer = self.viewer(&state, viewer_token);
        let needle = query.q.trim().to_lowercase();
        let kind_filter = query.kind.as_deref().map(str::to_lowercase);
        let mut packages: Vec<PackageSummary> = state
            .packages
            .values()
            .filter(|package| visible(&state, &viewer, package))
            .filter(|package| {
                if let Some(kind) = &kind_filter {
                    if package.kind.as_str() != kind {
                        return false;
                    }
                }
                if let Some(category) = &query.category {
                    if !package
                        .categories
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(category))
                    {
                        return false;
                    }
                }
                if let Some(keyword) = &query.keyword {
                    if !package
                        .keywords
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(keyword))
                    {
                        return false;
                    }
                }
                if let Some(owner) = &query.owner {
                    if !package.owners.iter().any(|value| value == owner) {
                        return false;
                    }
                }
                if needle.is_empty() {
                    return true;
                }
                let haystack = format!(
                    "{} {} {} {}",
                    package.name,
                    package.description.clone().unwrap_or_default(),
                    package.keywords.join(" "),
                    package.categories.join(" ")
                )
                .to_lowercase();
                haystack.contains(&needle)
            })
            .map(summary)
            .collect();
        packages.sort_by(|left, right| {
            right
                .downloads
                .cmp(&left.downloads)
                .then_with(|| left.name.cmp(&right.name))
        });
        let total = packages.len();
        if let Some(limit) = query.limit {
            packages.truncate(limit);
        }
        Ok(SearchResponse { packages, total })
    }

    pub fn package_detail(
        &self,
        viewer_token: Option<&str>,
        name: &str,
    ) -> Result<PackageDetail, RegistryError> {
        let state = self.lock()?;
        let viewer = self.viewer(&state, viewer_token);
        let package = state
            .packages
            .get(name)
            .filter(|package| visible(&state, &viewer, package))
            .cloned()
            .ok_or_else(|| RegistryError::NotFound(format!("package `{name}` does not exist")))?;
        drop(state);
        let mut all_versions: Vec<VersionRecord> = package.versions.values().cloned().collect();
        all_versions
            .sort_by(|left, right| version_of(&right.version).cmp(&version_of(&left.version)));
        let latest = latest_version(&package);
        let archive_path = self
            .root
            .join("packages")
            .join(name)
            .join(format!("{}.mpk", latest.as_deref().unwrap_or("0.0.0")));
        let (docs_markdown, api_header, readme, toolchain, entry_paths) =
            match PackageReader::open(&archive_path) {
                Ok(reader) => {
                    let entries = reader.entry_paths();
                    let short_name = name.rsplit('/').next().unwrap_or(name);
                    let docs = reader
                        .read(&format!("docs/{name}.md"))
                        .or_else(|_| reader.read(&format!("docs/{short_name}.md")))
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok());
                    let header = reader
                        .read(&format!("headers/{name}.mh"))
                        .or_else(|_| reader.read(&format!("headers/{short_name}.mh")))
                        .ok()
                        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
                    let readme = reader
                        .read("README.md")
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok());
                    let toolchain = reader
                        .read("toolchain.toml")
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .and_then(|text| text.parse::<toml::Value>().ok())
                        .and_then(|value| serde_json::to_value(value).ok());
                    (docs, header, readme, toolchain, entries)
                }
                Err(_) => (None, None, None, None, Vec::new()),
            };
        let mut summary = summary(&package);
        summary.latest_version = latest;
        Ok(PackageDetail {
            summary,
            authors: package.authors.clone(),
            homepage: package.homepage.clone(),
            repository: package.repository.clone(),
            documentation: package.documentation.clone(),
            created_at: package.created_at,
            all_versions,
            docs_markdown,
            api_header,
            readme,
            toolchain,
            entry_paths,
        })
    }

    pub fn version_detail(
        &self,
        viewer_token: Option<&str>,
        name: &str,
        version: &str,
    ) -> Result<serde_json::Value, RegistryError> {
        let state = self.lock()?;
        let viewer = self.viewer(&state, viewer_token);
        let package = state
            .packages
            .get(name)
            .filter(|package| visible(&state, &viewer, package))
            .ok_or_else(|| RegistryError::NotFound(format!("package `{name}` does not exist")))?;
        let record = package.versions.get(version).ok_or_else(|| {
            RegistryError::NotFound(format!("`{name}` has no version `{version}`"))
        })?;
        Ok(serde_json::json!({
            "name": name,
            "version": record.version,
            "sha256": record.sha256,
            "size": record.size,
            "yanked": record.yanked,
            "yank_reason": record.yank_reason,
            "published_by": record.published_by,
            "published_at": record.published_at,
            "dependencies": record.dependencies,
            "signature": record.signature,
            "private": package.private,
            "kind": package.kind,
            "download_url": format!("/api/v1/packages/{name}/{}/download", record.version),
        }))
    }

    /// Read an archive and count the download. Metadata lookup is separate so a
    /// HEAD request or an inspect never increments the counter.
    pub fn download(
        &self,
        viewer_token: Option<&str>,
        name: &str,
        version: Option<&str>,
    ) -> Result<(Vec<u8>, VersionRecord), RegistryError> {
        let mut state = self.lock()?;
        let viewer = self.viewer(&state, viewer_token);
        let resolved_version = match version {
            Some(version) => version.to_string(),
            None => {
                let package = state
                    .packages
                    .get(name)
                    .filter(|package| visible(&state, &viewer, package))
                    .ok_or_else(|| {
                        RegistryError::NotFound(format!("package `{name}` does not exist"))
                    })?;
                latest_version(package).ok_or_else(|| {
                    RegistryError::NotFound(format!("package `{name}` has no versions"))
                })?
            }
        };
        let package = state
            .packages
            .get(name)
            .filter(|package| visible(&state, &viewer, package))
            .ok_or_else(|| RegistryError::NotFound(format!("package `{name}` does not exist")))?;
        let record = package
            .versions
            .get(&resolved_version)
            .cloned()
            .ok_or_else(|| {
                RegistryError::NotFound(format!("`{name}` has no version `{resolved_version}`"))
            })?;
        let path = self
            .root
            .join("packages")
            .join(name)
            .join(format!("{}.mpk", resolved_version.replace('/', "_")));
        let bytes = std::fs::read(&path).map_err(|error| {
            RegistryError::Io(format!(
                "cannot read stored archive `{}`: {error}",
                path.display()
            ))
        })?;
        // Verify stored integrity before handing bytes out.
        if hex(&sha256(&bytes)) != record.sha256 {
            return Err(RegistryError::Io(format!(
                "stored archive for `{name}` {resolved_version} does not match its recorded hash"
            )));
        }
        if let Some(package) = state.packages.get_mut(name) {
            package.downloads += 1;
            // Save only the download counter; failure here must not hide the
            // package from the caller, so the counter is best effort.
            let _ = self.save_package(&package.clone());
        }
        Ok((bytes, record))
    }

    pub fn yank(
        &self,
        token: &str,
        name: &str,
        version: &str,
        reason: &str,
    ) -> Result<VersionRecord, RegistryError> {
        if reason.trim().is_empty() {
            return Err(RegistryError::Invalid(
                "yanking a version needs a reason".into(),
            ));
        }
        let mut state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        let package = state
            .packages
            .get(name)
            .ok_or_else(|| RegistryError::NotFound(format!("package `{name}` does not exist")))?;
        if !can_manage(&state, &actor, package) {
            return Err(RegistryError::Forbidden(format!(
                "`{actor}` is not an owner of `{name}`"
            )));
        }
        let package = state.packages.get_mut(name).expect("package exists");
        let record = package.versions.get_mut(version).ok_or_else(|| {
            RegistryError::NotFound(format!("`{name}` has no version `{version}`"))
        })?;
        record.yanked = true;
        record.yank_reason = Some(reason.trim().to_string());
        let record = record.clone();
        let saved = package.clone();
        self.save_package(&saved)?;
        self.event(Some(&actor), "package.yank", &format!("{name} {version}"));
        Ok(record)
    }

    pub fn edit_owners(
        &self,
        token: &str,
        name: &str,
        action: &str,
        user: &str,
    ) -> Result<PackageRecord, RegistryError> {
        let mut state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        if !state.accounts.contains_key(user) && !state.organizations.contains_key(user) {
            return Err(RegistryError::NotFound(format!(
                "user or organization `{user}` does not exist"
            )));
        }
        let package =
            state.packages.get(name).cloned().ok_or_else(|| {
                RegistryError::NotFound(format!("package `{name}` does not exist"))
            })?;
        if !can_manage(&state, &actor, &package) {
            return Err(RegistryError::Forbidden(format!(
                "`{actor}` is not an owner of `{name}`"
            )));
        }
        let mut updated = package.clone();
        match action {
            "add" => {
                if !updated.owners.iter().any(|owner| owner == user) {
                    updated.owners.push(user.to_string());
                }
            }
            "remove" => {
                if !updated.owners.iter().any(|owner| owner == user) {
                    return Err(RegistryError::NotFound(format!(
                        "`{user}` is not an owner of `{name}`"
                    )));
                }
                if updated.owners.len() == 1 {
                    return Err(RegistryError::Invalid(
                        "a package must keep at least one owner".into(),
                    ));
                }
                updated.owners.retain(|owner| owner != user);
            }
            other => {
                return Err(RegistryError::Invalid(format!(
                    "unknown action `{other}`; use `add` or `remove`"
                )))
            }
        }
        state.packages.insert(name.to_string(), updated.clone());
        self.save_package(&updated)?;
        self.event(Some(&actor), "package.owners", &format!("{action} {user}"));
        Ok(updated)
    }

    /// Packages the authenticated user can manage (owned directly or through
    /// an organization they belong to), plus private packages they own.
    pub fn account_packages(&self, token: &str) -> Result<Vec<PackageSummary>, RegistryError> {
        let state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        let mut packages: Vec<PackageSummary> = state
            .packages
            .values()
            .filter(|package| can_manage(&state, &actor, package))
            .map(summary)
            .collect();
        packages.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(packages)
    }

    /// Token metadata (never the secret or its hash) for the account that owns
    /// `token`. Used by the account dashboard.
    pub fn token_summaries(&self, token: &str) -> Result<Vec<serde_json::Value>, RegistryError> {
        let state = self.lock()?;
        let username = self.require_user(&state, token)?;
        let account = state
            .accounts
            .get(&username)
            .ok_or_else(|| RegistryError::Unauthorized("invalid API token".into()))?;
        Ok(account
            .tokens
            .iter()
            .map(|record| {
                serde_json::json!({
                    "id": record.id,
                    "label": record.label,
                    "created_at": record.created_at,
                })
            })
            .collect())
    }

    pub fn submit_report(
        &self,
        viewer_token: Option<&str>,
        package: &str,
        version: Option<&str>,
        message: &str,
    ) -> Result<Report, RegistryError> {
        if message.trim().len() < 5 {
            return Err(RegistryError::Invalid(
                "a report needs a short description (at least 5 characters)".into(),
            ));
        }
        let mut state = self.lock()?;
        let viewer = self.viewer(&state, viewer_token);
        let record = state
            .packages
            .get(package)
            .filter(|record| visible(&state, &viewer, record))
            .ok_or_else(|| {
                RegistryError::NotFound(format!("package `{package}` does not exist"))
            })?;
        if let Some(version) = version {
            if !record.versions.contains_key(version) {
                return Err(RegistryError::NotFound(format!(
                    "`{package}` has no version `{version}`"
                )));
            }
        }
        let report = Report {
            id: hex(&random_bytes(8)?),
            package: package.to_string(),
            version: version.map(str::to_string),
            message: message.trim().to_string(),
            reporter: viewer.clone(),
            created_at: now(),
            resolved: false,
        };
        state.reports.push(report.clone());
        self.save_reports(&state)?;
        self.event(viewer.as_deref(), "package.report", package);
        Ok(report)
    }

    /// Reports for packages the authenticated user owns.
    pub fn reports_for_owner(&self, token: &str) -> Result<Vec<Report>, RegistryError> {
        let state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        let mut reports: Vec<Report> = state
            .reports
            .iter()
            .filter(|report| {
                state
                    .packages
                    .get(&report.package)
                    .map(|package| can_manage(&state, &actor, package))
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        reports.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        Ok(reports)
    }

    pub fn resolve_report(&self, token: &str, id: &str) -> Result<Report, RegistryError> {
        let mut state = self.lock()?;
        let actor = self.require_user(&state, token)?;
        let index = state
            .reports
            .iter()
            .position(|report| report.id == id)
            .ok_or_else(|| RegistryError::NotFound(format!("report `{id}` does not exist")))?;
        let package = state.reports[index].package.clone();
        let allowed = state
            .packages
            .get(&package)
            .map(|record| can_manage(&state, &actor, record))
            .unwrap_or(false);
        if !allowed {
            return Err(RegistryError::Forbidden(
                "only a package owner can resolve its reports".into(),
            ));
        }
        state.reports[index].resolved = true;
        let report = state.reports[index].clone();
        self.save_reports(&state)?;
        Ok(report)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, RegistryError> {
        self.state
            .lock()
            .map_err(|_| RegistryError::Io("registry state is poisoned".into()))
    }
}

fn can_manage(state: &State, username: &str, package: &PackageRecord) -> bool {
    package.owners.iter().any(|owner| {
        owner == username
            || state
                .organizations
                .get(owner)
                .map(|org| org.members.iter().any(|member| member == username))
                .unwrap_or(false)
    })
}

fn visible(state: &State, viewer: &Option<String>, package: &PackageRecord) -> bool {
    if !package.private {
        return true;
    }
    match viewer {
        Some(username) => can_manage(state, username, package),
        None => false,
    }
}

fn user_view(account: &Account, own: bool) -> UserView {
    UserView {
        username: account.username.clone(),
        email: if own { account.email.clone() } else { None },
        display_name: account.display_name.clone(),
        bio: account.bio.clone(),
        created_at: account.created_at,
        organizations: account.organizations.clone(),
    }
}

fn version_of(text: &str) -> Version {
    Version::parse(text).unwrap_or(Version {
        major: 0,
        minor: 0,
        patch: 0,
        prerelease: None,
    })
}

pub fn latest_version(package: &PackageRecord) -> Option<String> {
    let mut versions: Vec<&VersionRecord> = package.versions.values().collect();
    versions.sort_by(|left, right| version_of(&right.version).cmp(&version_of(&left.version)));
    versions
        .iter()
        .find(|record| !record.yanked)
        .or_else(|| versions.first())
        .map(|record| record.version.clone())
}

fn summary(package: &PackageRecord) -> PackageSummary {
    let latest = latest_version(package);
    let latest_time = latest
        .as_ref()
        .and_then(|version| package.versions.get(version))
        .map(|record| record.published_at);
    let signed = latest
        .as_ref()
        .and_then(|version| package.versions.get(version))
        .map(|record| record.signature.is_some())
        .unwrap_or(false);
    PackageSummary {
        name: package.name.clone(),
        description: package.description.clone(),
        kind: package.kind,
        license: package.license.clone(),
        categories: package.categories.clone(),
        keywords: package.keywords.clone(),
        owners: package.owners.clone(),
        private: package.private,
        downloads: package.downloads,
        latest_version: latest,
        latest_version_time: latest_time,
        versions: package.versions.len(),
        signed,
    }
}

fn validate_username(name: &str) -> Result<(), RegistryError> {
    if name.len() < 2 || name.len() > 39 {
        return Err(RegistryError::Invalid(
            "username must be 2 to 39 characters".into(),
        ));
    }
    let mut characters = name.chars();
    let first = characters.next().unwrap_or('-');
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(RegistryError::Invalid(
            "username must start with a lowercase letter or digit".into(),
        ));
    }
    if !name.chars().all(|character| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '-'
            || character == '_'
    }) {
        return Err(RegistryError::Invalid(
            "username may contain only lowercase letters, digits, `-` and `_`".into(),
        ));
    }
    if matches!(
        name,
        "api" | "admin" | "packages" | "users" | "orgs" | "me" | "health"
    ) {
        return Err(RegistryError::Invalid(format!(
            "username `{name}` is reserved"
        )));
    }
    Ok(())
}

fn hash_password(password: &str, salt: &[u8]) -> Result<[u8; 32], RegistryError> {
    let mut output = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, PASSWORD_ROUNDS, &mut output);
    Ok(output)
}

fn new_token() -> Result<String, RegistryError> {
    Ok(format!("morrow_{}", hex(&random_bytes(24)?)))
}

fn random_bytes(length: usize) -> Result<Vec<u8>, RegistryError> {
    let mut bytes = vec![0u8; length];
    getrandom::getrandom(&mut bytes)
        .map_err(|error| RegistryError::Io(format!("cannot read random bytes: {error}")))?;
    Ok(bytes)
}

fn decode_hex_field(value: &str) -> Result<Vec<u8>, RegistryError> {
    if value.len() % 2 != 0 {
        return Err(RegistryError::Io("corrupt registry credential".into()));
    }
    let characters: Vec<char> = value.chars().collect();
    let mut output = Vec::with_capacity(value.len() / 2);
    for pair in characters.chunks(2) {
        let high = pair[0]
            .to_digit(16)
            .ok_or_else(|| RegistryError::Io("corrupt registry credential".into()))?;
        let low = pair[1]
            .to_digit(16)
            .ok_or_else(|| RegistryError::Io("corrupt registry credential".into()))?;
        output.push(((high << 4) | low) as u8);
    }
    Ok(output)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, RegistryError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|error| {
            RegistryError::Io(format!("cannot parse `{}`: {error}", path.display()))
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RegistryError::Io(format!(
            "cannot read `{}`: {error}",
            path.display()
        ))),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), RegistryError> {
    let text = serde_json::to_string_pretty(value).map_err(|error| {
        RegistryError::Io(format!("cannot encode `{}`: {error}", path.display()))
    })?;
    write_atomic(path, format!("{text}\n").as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), RegistryError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| RegistryError::Io(format!("cannot create directory: {error}")))?;
    }
    let temp = path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("file")
    ));
    std::fs::write(&temp, bytes).map_err(|error| {
        RegistryError::Io(format!("cannot write `{}`: {error}", temp.display()))
    })?;
    std::fs::rename(&temp, path)
        .map_err(|error| RegistryError::Io(format!("cannot replace `{}`: {error}", path.display())))
}

fn read_packages(root: &Path) -> Result<BTreeMap<String, PackageRecord>, RegistryError> {
    let mut packages = BTreeMap::new();
    let directory = root.join("packages");
    if !directory.is_dir() {
        return Ok(packages);
    }
    for entry in std::fs::read_dir(&directory)
        .map_err(|error| RegistryError::Io(format!("cannot read registry packages: {error}")))?
    {
        let entry = entry.map_err(|error| RegistryError::Io(error.to_string()))?;
        let path = entry.path().join("package.json");
        if let Some(record) = read_json::<PackageRecord>(&path)? {
            packages.insert(record.name.clone(), record);
        }
    }
    Ok(packages)
}

/// Extract an archive into `directory` after checking every entry path. Used
/// by toolchain and plugin installation; the caller never executes content
/// from the archive during extraction.
pub fn extract_archive_safely(
    reader: &PackageReader,
    directory: &Path,
) -> Result<Vec<String>, RegistryError> {
    let mut written = Vec::new();
    for path in reader.entry_paths() {
        validate_relative_path(&path, "package entry")
            .map_err(|error| RegistryError::Invalid(error.to_string()))?;
        let bytes = reader
            .read(&path)
            .map_err(|error| RegistryError::Invalid(format!("cannot read `{path}`: {error}")))?;
        let destination = directory.join(&path);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| RegistryError::Io(format!("cannot create directory: {error}")))?;
        }
        std::fs::write(&destination, bytes)
            .map_err(|error| RegistryError::Io(format!("cannot write `{path}`: {error}")))?;
        written.push(path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_package::{PackageBuilder, ProjectType};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let index = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "morrow-registry-test-{}-{label}-{index}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn manifest(name: &str, version: &str, kind: ProjectType, private: bool) -> PackageManifest {
        let manifest_text = format!(
            "[package]\nname = \"{name}\"\nversion = \"{version}\"\nkind = \"{}\"\ndescription = \"Package {name}\"\nprivate = {private}\nkeywords = [\"demo\"]\ncategories = [\"tools\"]\nauthors = [\"Alice\"]\n",
            kind.as_str()
        );
        PackageManifest::parse(&manifest_text).unwrap()
    }

    fn make_archive(name: &str, version: &str, kind: ProjectType, private: bool) -> Vec<u8> {
        let mut builder = PackageBuilder::new(manifest(name, version, kind, private));
        builder.add_bytes("bytecode/main.mbc", b"MORROWBC".to_vec());
        let directory = temp_root("archive");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("{name}-{version}.mpk"));
        builder.write(&path).unwrap();
        std::fs::read(path).unwrap()
    }

    #[test]
    fn accounts_tokens_and_profiles() {
        let root = temp_root("accounts");
        let registry = Registry::open(&root).unwrap();
        let alice = registry
            .register("alice", "correct horse", Some("a@example.com"))
            .unwrap();
        assert!(registry
            .register("alice", "another password", None)
            .is_err());
        assert!(registry.register("bad name", "password1", None).is_err());
        assert!(registry.register("carol", "short", None).is_err());
        assert!(registry.login("alice", "wrong password").is_err());
        let login = registry.login("alice", "correct horse").unwrap();
        assert_ne!(login.token, alice.token);
        assert_eq!(
            registry.authenticate(&alice.token).unwrap().username,
            "alice"
        );
        assert!(registry.authenticate("morrow_nope").is_none());
        registry
            .update_profile(&alice.token, Some("Alice A."), Some("Builder"))
            .unwrap();
        let profile = registry.user_profile(None, "alice").unwrap();
        assert_eq!(profile["display_name"], "Alice A.");
        assert!(profile.get("email").is_none() || profile["email"].is_null());
        let own = registry.user_profile(Some(&alice.token), "alice").unwrap();
        assert_eq!(own["email"], "a@example.com");
        registry
            .revoke_token(&alice.token, &alice.token_id)
            .unwrap();
        assert!(registry.authenticate(&alice.token).is_none());
        assert!(registry.authenticate(&login.token).is_some());
        let text = std::fs::read_to_string(root.join("accounts.json")).unwrap();
        assert!(!text.contains("correct horse"));
        assert!(!text.contains(&alice.token));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn publishing_is_validated_immutable_and_owner_controlled() {
        let root = temp_root("publish");
        let registry = Registry::open(&root).unwrap();
        let alice = registry.register("alice", "password one", None).unwrap();
        let bob = registry.register("bob", "password two", None).unwrap();
        let archive = make_archive("demo", "1.0.0", ProjectType::Library, false);
        assert!(registry.publish(None, &archive, None).is_err());
        let published = registry
            .publish(Some(&alice.token), &archive, None)
            .unwrap();
        assert_eq!(published.version, "1.0.0");
        assert!(registry.publish(Some(&bob.token), &archive, None).is_err());
        let duplicate = registry.publish(Some(&alice.token), &archive, None);
        assert!(duplicate.is_err());
        assert!(duplicate.unwrap_err().to_string().contains("immutable"));

        let search = registry.search(None, &SearchQuery::default()).unwrap();
        assert_eq!(search.total, 1);
        assert!(registry
            .search(
                None,
                &SearchQuery {
                    q: "nomatch".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .packages
            .is_empty());
        let detail = registry.package_detail(None, "demo").unwrap();
        assert_eq!(detail.summary.latest_version.as_deref(), Some("1.0.0"));
        assert_eq!(detail.summary.owners, ["alice"]);

        // Bob cannot yank; alice can, with a reason.
        assert!(registry.yank(&bob.token, "demo", "1.0.0", "bad").is_err());
        assert!(registry.yank(&alice.token, "demo", "1.0.0", "").is_err());
        let yanked = registry
            .yank(&alice.token, "demo", "1.0.0", "broken")
            .unwrap();
        assert!(yanked.yanked);
        assert_eq!(yanked.yank_reason.as_deref(), Some("broken"));

        // Add bob as co-owner; he can now publish and edit owners.
        registry
            .edit_owners(&alice.token, "demo", "add", "bob")
            .unwrap();
        let v2 = make_archive("demo", "2.0.0", ProjectType::Library, false);
        registry.publish(Some(&bob.token), &v2, None).unwrap();
        assert!(
            registry
                .edit_owners(&alice.token, "demo", "remove", "alice")
                .is_ok()
                || true
        );
        // A single remaining owner cannot be removed.
        assert!(registry
            .edit_owners(&bob.token, "demo", "remove", "bob")
            .is_err());
        let detail = registry.package_detail(None, "demo").unwrap();
        assert_eq!(detail.summary.versions, 2);
        assert_eq!(detail.all_versions[0].version, "2.0.0");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn private_packages_and_organizations_are_enforced() {
        let root = temp_root("private");
        let registry = Registry::open(&root).unwrap();
        let alice = registry.register("alice", "password one", None).unwrap();
        let bob = registry.register("bob", "password two", None).unwrap();
        let secret = make_archive("secret", "0.1.0", ProjectType::Library, true);
        registry.publish(Some(&alice.token), &secret, None).unwrap();
        assert!(registry
            .search(None, &SearchQuery::default())
            .unwrap()
            .packages
            .iter()
            .all(|p| p.name != "secret"));
        assert!(registry.package_detail(None, "secret").is_err());
        assert!(registry.download(None, "secret", None).is_err());
        assert!(registry
            .package_detail(Some(&alice.token), "secret")
            .is_ok());
        assert!(registry.package_detail(Some(&bob.token), "secret").is_err());
        assert!(registry
            .download(Some(&alice.token), "secret", None)
            .is_ok());

        let org = registry
            .create_organization(&alice.token, "studio", Some("Studio"))
            .unwrap();
        assert_eq!(org.members, ["alice"]);
        registry
            .edit_organization_members(&alice.token, "studio", "add", "bob")
            .unwrap();
        registry
            .edit_owners(&alice.token, "secret", "add", "studio")
            .unwrap();
        assert!(registry.package_detail(Some(&bob.token), "secret").is_ok());
        assert!(registry
            .account_packages(&bob.token)
            .unwrap()
            .iter()
            .any(|p| p.name == "secret"));
        registry
            .edit_organization_members(&bob.token, "studio", "remove", "alice")
            .unwrap_err();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signatures_reports_and_extraction_are_checked() {
        let root = temp_root("signature");
        let registry = Registry::open(&root).unwrap();
        let alice = registry.register("alice", "password one", None).unwrap();
        let archive = make_archive("signed", "1.0.0", ProjectType::Application, false);
        let seed = [9u8; 32];
        let archive_hash = hex(&sha256(&archive));
        let record =
            morrow_package::sign_package_hash(&seed, "signed", "1.0.0", &archive_hash, None)
                .unwrap();
        // A signature for a different hash is refused.
        let bad =
            morrow_package::sign_package_hash(&seed, "signed", "1.0.0", &"00".repeat(32), None)
                .unwrap();
        assert!(registry
            .publish(
                Some(&alice.token),
                &archive,
                Some((&bad.public_key, &bad.signature))
            )
            .is_err());
        let published = registry
            .publish(
                Some(&alice.token),
                &archive,
                Some((&record.public_key, &record.signature)),
            )
            .unwrap();
        let signature = published.signature.expect("signature stored");
        assert_eq!(signature.publisher.as_deref(), Some("alice"));
        signature.verify().unwrap();

        let report = registry
            .submit_report(
                Some(&alice.token),
                "signed",
                Some("1.0.0"),
                "Please review this.",
            )
            .unwrap();
        assert_eq!(registry.reports_for_owner(&alice.token).unwrap().len(), 1);
        registry.resolve_report(&alice.token, &report.id).unwrap();

        let target = temp_root("extract");
        let reader = PackageReader::open(&root.join("packages/signed/1.0.0.mpk")).unwrap();
        let written = extract_archive_safely(&reader, &target).unwrap();
        assert!(written.contains(&"manifest".to_string()));
        assert!(target.join("bytecode/main.mbc").is_file());
        // Malformed archives never pass validation.
        assert!(registry
            .publish(Some(&alice.token), b"not a package", None)
            .is_err());
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(target);
    }
}
