//! Project dependency modules for the language server.
//!
//! The server reads `morrow.toml`, loads every dependency (from a path, the
//! project or shared cache, or the registry when the package is missing),
//! turns its `.mh` header, C headers or source into a `ModuleApi` and collects
//! symbols for completion, hover and signature help.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use morrow_package::{
    cache_stem, import_name, surface_from_directory, surface_from_package, DependencySpec,
    PackageId, PackageManifest, PackageReader, PackageSurface,
};
use morrow_semantics::{
    build_project_sources, check_library_with_config, check_library_with_modules, module_api,
    CheckConfig, ModuleApi, ProjectSources,
};
use morrow_syntax::{parse_program, OopMode};

use crate::symbols::Symbols;

#[derive(Clone)]
pub struct ExternalFile {
    pub path: PathBuf,
    pub source: String,
    pub symbols: Symbols,
}

#[derive(Clone)]
pub struct ExternalModule {
    /// The name used by default in `use NAME`.
    pub primary: String,
    /// Other importable spellings: dependency key, package short name.
    pub names: Vec<String>,
    pub api: ModuleApi,
    pub symbols: Symbols,
    /// Source files backing this module (project files and package members).
    pub files: Vec<ExternalFile>,
    pub source_path: Option<PathBuf>,
}

impl ExternalModule {
    pub fn matches(&self, name: &str) -> bool {
        self.primary == name || self.names.iter().any(|candidate| candidate == name)
    }
}

#[derive(Clone)]
pub struct Project {
    pub root: Option<PathBuf>,
    pub modules: Vec<ExternalModule>,
    pub warnings: Vec<String>,
    pub sources: Option<ProjectSources>,
    pub diagnostics: Vec<(String, morrow_diagnostics::Diagnostic)>,
    pub mode: OopMode,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            root: None,
            modules: Vec::new(),
            warnings: Vec::new(),
            sources: None,
            diagnostics: Vec::new(),
            mode: OopMode::default(),
        }
    }
}

struct LoadedDependency {
    names: Vec<String>,
    api: ModuleApi,
    symbols: Symbols,
}

impl Project {
    pub fn load(root: &Path) -> Project {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut project = Project {
            root: Some(root.clone()),
            ..Project::default()
        };
        let manifest_path = root.join("morrow.toml");
        if !manifest_path.is_file() {
            return project;
        }
        let manifest = match PackageManifest::load(&manifest_path) {
            Ok(manifest) => manifest,
            Err(error) => {
                project.warnings.push(format!(
                    "cannot read `{}`: {error}",
                    manifest_path.display()
                ));
                return project;
            }
        };
        project.mode = manifest.oop_mode().unwrap_or_else(|error| {
            project
                .warnings
                .push(format!("invalid [language] oop_mode: {error}"));
            OopMode::default()
        });
        let mut dependencies: BTreeMap<String, DependencySpec> = manifest.dependencies.clone();
        for (name, spec) in &manifest.dev_dependencies {
            dependencies
                .entry(name.clone())
                .or_insert_with(|| spec.clone());
        }
        let mut loaded: Vec<LoadedDependency> = Vec::new();
        for (name, spec) in &dependencies {
            match load_dependency(&root, name, spec) {
                Ok((surface, canonical)) => {
                    let primary = surface.name.clone();
                    if primary.is_empty() {
                        continue;
                    }
                    let mut names: Vec<String> = Vec::new();
                    let mut push = |value: String| {
                        if !value.is_empty() && !names.contains(&value) {
                            names.push(value);
                        }
                    };
                    push(name.clone());
                    push(import_name(name));
                    push(import_name(&canonical));
                    let Some(mut api) = module_api(&primary, &surface.source) else {
                        project.warnings.push(format!(
                            "dependency `{name}`: header or source has syntax errors"
                        ));
                        continue;
                    };
                    api.name = primary;
                    api.names = names.clone();
                    api.is_dependency = true;
                    let parsed = parse_program(&surface.source);
                    let previous: Vec<ModuleApi> = loaded
                        .iter()
                        .map(|dependency| dependency.api.clone())
                        .collect();
                    let checked = check_library_with_modules(&parsed.program, &previous);
                    let symbols =
                        Symbols::collect(&parsed.program, &surface.source, &checked.types);
                    loaded.push(LoadedDependency {
                        names,
                        api,
                        symbols,
                    });
                }
                Err(error) => project
                    .warnings
                    .push(format!("dependency `{name}`: {error}")),
            }
        }
        let dependency_apis: Vec<ModuleApi> = loaded
            .iter()
            .map(|dependency| dependency.api.clone())
            .collect();
        let sources = build_project_sources(&root, project.mode, &dependency_apis);
        project.diagnostics = sources.diagnostics.clone();
        for (path, diagnostic) in &sources.diagnostics {
            if !diagnostic.is_error() {
                project
                    .warnings
                    .push(format!("{path}: {}", diagnostic.message));
            }
        }
        let mut slots: Vec<Option<ExternalModule>> = vec![None; sources.modules.len()];
        for (index, dependency) in loaded.into_iter().enumerate() {
            let Some(api) = sources.modules.get(index).cloned() else {
                continue;
            };
            slots[index] = Some(ExternalModule {
                primary: api.name.clone(),
                names: dependency.names,
                api,
                symbols: dependency.symbols,
                files: Vec::new(),
                source_path: None,
            });
        }
        let mut package_files: HashMap<usize, Vec<ExternalFile>> = HashMap::new();
        let mut package_apis: HashMap<usize, ModuleApi> = HashMap::new();
        for file in &sources.files {
            let config = sources.config_for_file(file);
            let checked = check_library_with_config(&file.program, &sources.modules, config);
            let file_symbols = Symbols::collect(&file.program, &file.source, &checked.types);
            let Some(api) = sources.modules.get(file.file_api_index).cloned() else {
                continue;
            };
            let external_file = ExternalFile {
                path: file.absolute_path.clone(),
                source: file.source.clone(),
                symbols: file_symbols.clone(),
            };
            slots[file.file_api_index] = Some(ExternalModule {
                primary: api.name.clone(),
                names: api.names.clone(),
                api,
                symbols: file_symbols,
                files: vec![external_file.clone()],
                source_path: Some(file.absolute_path.clone()),
            });
            if let Some(package_index) = file.package_api_index {
                package_files
                    .entry(package_index)
                    .or_default()
                    .push(external_file);
                if let Some(api) = sources.modules.get(package_index) {
                    package_apis.insert(package_index, api.clone());
                }
            }
        }
        for (index, files) in package_files {
            let Some(api) = package_apis
                .remove(&index)
                .or_else(|| sources.modules.get(index).cloned())
            else {
                continue;
            };
            let mut symbols = Symbols {
                items: Vec::new(),
                locals: Vec::new(),
            };
            for file in &files {
                symbols.items.extend(file.symbols.items.iter().cloned());
            }
            slots[index] = Some(ExternalModule {
                primary: api.name.clone(),
                names: api.names.clone(),
                api,
                symbols,
                files,
                source_path: None,
            });
        }
        for (index, api) in sources.modules.iter().enumerate() {
            if slots[index].is_some() {
                continue;
            }
            slots[index] = Some(ExternalModule {
                primary: api.name.clone(),
                names: api.names.clone(),
                api: api.clone(),
                symbols: Symbols {
                    items: Vec::new(),
                    locals: Vec::new(),
                },
                files: Vec::new(),
                source_path: api.source_path.clone(),
            });
        }
        project.modules = slots.into_iter().flatten().collect();
        project.sources = Some(sources);
        project
    }

    /// Checker configuration for a source path, using the project's mode.
    /// The package is read from the source itself so unsaved edits apply.
    pub fn config_for_path(&self, path: &Path) -> CheckConfig {
        let mut config = self
            .sources
            .as_ref()
            .map(|sources| sources.config_for_path(path))
            .unwrap_or_else(|| CheckConfig {
                oop_mode: self.mode,
                current_file: None,
                current_package: None,
            });
        config.current_package = None;
        config
    }

    /// Project-level diagnostics (for example cross-package cycles) for a file.
    pub fn diagnostics_for_path(&self, path: &Path) -> Vec<morrow_diagnostics::Diagnostic> {
        let Some(sources) = &self.sources else {
            return Vec::new();
        };
        let Some(file) = sources.file_by_path(path) else {
            return Vec::new();
        };
        self.diagnostics
            .iter()
            .filter(|(relative, _)| relative == &file.relative_path)
            .map(|(_, diagnostic)| diagnostic.clone())
            .collect()
    }
}

fn load_dependency(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
) -> Result<(PackageSurface, String), String> {
    if let Some(path) = &spec.path {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        if path.is_dir() {
            let surface = surface_from_directory(&path).map_err(|error| error.to_string())?;
            let canonical = manifest_name(&path).unwrap_or_else(|| name.to_string());
            return Ok((surface, canonical));
        }
        if path.is_file() {
            let reader = PackageReader::open(&path).map_err(|error| error.to_string())?;
            reader.validate().map_err(|error| error.to_string())?;
            return package_surface(reader);
        }
        return Err(format!(
            "path `{}` is neither a package nor a directory",
            path.display()
        ));
    }
    if let Some(reader) = cached_reader(root, name, spec.version.as_deref()) {
        return package_surface(reader);
    }
    let reader = fetch_registry(root, name, spec)?;
    package_surface(reader)
}

fn manifest_name(directory: &Path) -> Option<String> {
    PackageManifest::load(directory)
        .ok()
        .map(|manifest| manifest.package.name)
}

fn package_surface(reader: PackageReader) -> Result<(PackageSurface, String), String> {
    let canonical = reader.manifest().package.name.clone();
    let surface = surface_from_package(&reader).map_err(|error| error.to_string())?;
    Ok((surface, canonical))
}

fn candidate_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if let Ok(id) = PackageId::parse(name) {
        names.push(id.canonical());
        if !id.is_qualified() {
            if let Ok(candidates) = PackageId::official_candidates(id.name()) {
                for candidate in candidates {
                    names.push(candidate.canonical());
                }
            }
        }
    }
    let mut seen = HashSet::new();
    names.retain(|candidate| seen.insert(candidate.clone()));
    names
}

fn matches_candidate(package_name: &str, candidates: &[String]) -> bool {
    candidates.iter().any(|candidate| {
        candidate == package_name
            || PackageId::parse(candidate).is_ok_and(|id| id.canonical() == package_name)
    })
}

fn cached_reader(root: &Path, name: &str, version: Option<&str>) -> Option<PackageReader> {
    let candidates = candidate_names(name);
    let project = root.join(".morrow/packages");
    for candidate in &candidates {
        let path = project.join(format!("{}.mpk", cache_stem(candidate)));
        if let Ok(reader) = PackageReader::open(&path) {
            if version_matches(&reader.manifest().package.version, version) {
                return Some(reader);
            }
        }
    }
    if let Some(reader) = scan_cache(&project, &candidates, version) {
        return Some(reader);
    }
    let global = cache_root().join("packages");
    for candidate in &candidates {
        let stem = cache_stem(candidate);
        if let Some(version) = version {
            if is_exact_version(version) {
                let path = global.join(format!("{stem}-{version}.mpk"));
                if let Ok(reader) = PackageReader::open(&path) {
                    if version_matches(&reader.manifest().package.version, Some(version)) {
                        return Some(reader);
                    }
                }
            }
        }
    }
    scan_cache(&global, &candidates, version)
}

fn scan_cache(
    directory: &Path,
    candidates: &[String],
    version: Option<&str>,
) -> Option<PackageReader> {
    let entries = std::fs::read_dir(directory).ok()?;
    let mut matches: Vec<(String, PackageReader)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
            continue;
        }
        let Ok(reader) = PackageReader::open(&path) else {
            continue;
        };
        let package = &reader.manifest().package;
        if matches_candidate(&package.name, candidates)
            && version_matches(&package.version, version)
        {
            matches.push((package.version.clone(), reader));
        }
    }
    matches.sort_by(|left, right| version_key(&left.0).cmp(&version_key(&right.0)));
    matches.pop().map(|(_, reader)| reader)
}

fn version_key(version: &str) -> (u64, u64, u64) {
    let core = version.split(['-', '+']).next().unwrap_or(version);
    let mut parts = core.split('.').map(|part| part.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn is_exact_version(version: &str) -> bool {
    let version = version.trim();
    !version.is_empty()
        && version.chars().next().is_some_and(|ch| ch.is_ascii_digit())
        && !version.contains(['^', '~', '*', '>', '<', '=', ' '])
}

fn version_matches(version: &str, requirement: Option<&str>) -> bool {
    let Some(requirement) = requirement.map(str::trim).filter(|text| !text.is_empty()) else {
        return true;
    };
    if requirement == "*" {
        return true;
    }
    let (operator, rest) = if let Some(rest) = requirement.strip_prefix(">=") {
        (">=", rest)
    } else if let Some(rest) = requirement.strip_prefix("<=") {
        ("<=", rest)
    } else if let Some(rest) = requirement.strip_prefix('>') {
        (">", rest)
    } else if let Some(rest) = requirement.strip_prefix('<') {
        ("<", rest)
    } else if let Some(rest) = requirement.strip_prefix('^') {
        ("^", rest)
    } else if let Some(rest) = requirement.strip_prefix('~') {
        ("~", rest)
    } else if let Some(rest) = requirement.strip_prefix('=') {
        ("=", rest)
    } else {
        ("^", requirement)
    };
    let left = version_key(version);
    let right = version_key(rest.trim());
    match operator {
        ">=" => left >= right,
        "<=" => left <= right,
        ">" => left > right,
        "<" => left < right,
        "~" => left.0 == right.0 && left.1 == right.1 && left >= right,
        "^" => {
            if right.0 > 0 {
                left.0 == right.0 && left >= right
            } else if right.1 > 0 {
                left.0 == 0 && left.1 == right.1 && left >= right
            } else {
                left >= right
            }
        }
        _ => left == right,
    }
}

fn morrow_home() -> PathBuf {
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
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/morrow");
        }
    } else {
        if let Some(value) = std::env::var_os("XDG_DATA_HOME") {
            if !value.is_empty() {
                return PathBuf::from(value).join("morrow");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".local/share/morrow");
        }
    }
    PathBuf::from(".morrow-home")
}

fn cache_root() -> PathBuf {
    if std::env::var_os("MORROW_HOME").is_some() {
        return morrow_home().join("cache");
    }
    if cfg!(target_os = "windows") {
        if let Some(value) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(value).join("morrow/cache");
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Caches/morrow");
        }
    } else {
        if let Some(value) = std::env::var_os("XDG_CACHE_HOME") {
            if !value.is_empty() {
                return PathBuf::from(value).join("morrow");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache/morrow");
        }
    }
    morrow_home().join("cache")
}

#[derive(Default)]
struct LspConfig {
    default_registry: Option<String>,
    tokens: BTreeMap<String, String>,
}

fn load_config() -> LspConfig {
    let path = morrow_home().join("config.toml");
    let Ok(text) = std::fs::read_to_string(path) else {
        return LspConfig::default();
    };
    let Ok(value) = toml::from_str::<toml::Value>(&text) else {
        return LspConfig::default();
    };
    let mut config = LspConfig::default();
    if let Some(registry) = value.get("default_registry").and_then(toml::Value::as_str) {
        config.default_registry = Some(normalize_url(registry));
    }
    if let Some(registries) = value.get("registries").and_then(toml::Value::as_table) {
        for (url, entry) in registries {
            if let Some(token) = entry.get("token").and_then(toml::Value::as_str) {
                config
                    .tokens
                    .insert(normalize_url(url), token.trim().to_string());
            }
        }
    }
    config
}

fn normalize_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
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

fn registry_for(spec: &DependencySpec) -> Option<String> {
    if let Some(registry) = &spec.registry {
        if !registry.trim().is_empty() {
            return Some(normalize_url(registry));
        }
    }
    for name in ["MORROW_REGISTRY", "MORROW_REGISTRY_URL"] {
        if let Ok(value) = std::env::var(name) {
            if !value.trim().is_empty() {
                return Some(normalize_url(&value));
            }
        }
    }
    load_config().default_registry
}

fn token_for(registry: &str) -> Option<String> {
    if let Ok(token) = std::env::var("MORROW_TOKEN") {
        if !token.trim().is_empty() {
            return Some(token.trim().to_string());
        }
    }
    load_config().tokens.get(&normalize_url(registry)).cloned()
}

fn fetch_registry(root: &Path, name: &str, spec: &DependencySpec) -> Result<PackageReader, String> {
    let Some(registry) = registry_for(spec) else {
        return Err(
            "package is not cached and no registry is configured; set MORROW_REGISTRY or run `morrow install`"
                .into(),
        );
    };
    if registry.starts_with("http://") || registry.starts_with("https://") {
        return fetch_remote(root, name, spec, &registry);
    }
    let directory = PathBuf::from(&registry);
    if !directory.is_dir() {
        return Err(format!(
            "registry `{registry}` is not an http(s) URL or a directory"
        ));
    }
    let candidates = candidate_names(name);
    scan_cache(&directory, &candidates, spec.version.as_deref())
        .ok_or_else(|| format!("`{name}` was not found in registry `{registry}`"))
}

fn fetch_remote(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
    registry: &str,
) -> Result<PackageReader, String> {
    let token = token_for(registry);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(concat!("morrow-lsp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let get = |url: &str| -> Result<(u16, Vec<u8>), String> {
        let mut request = agent.get(url);
        if let Some(token) = &token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let mut response = request
            .call()
            .map_err(|error| format!("cannot reach registry `{registry}`: {error}"))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_vec()
            .map_err(|error| format!("cannot read registry response: {error}"))?;
        Ok((status, body))
    };
    let mut candidates = candidate_names(name);
    if let Ok(id) = PackageId::parse(name) {
        push_unique(&mut candidates, id.canonical());
    }
    let mut last_error = None;
    for candidate in &candidates {
        let metadata_url = format!("{registry}/api/v1/packages/{}", encode_segment(candidate));
        let (status, body) = get(&metadata_url)?;
        if status == 404 {
            continue;
        }
        if status < 200 || status >= 300 {
            last_error = Some(format!(
                "registry returned HTTP {status} for `{candidate}`: {}",
                String::from_utf8_lossy(&body).trim()
            ));
            continue;
        }
        let detail: serde_json::Value = serde_json::from_slice(&body)
            .map_err(|error| format!("registry returned invalid JSON: {error}"))?;
        let Some(version) = pick_version(&detail, spec.version.as_deref()) else {
            last_error = Some(format!(
                "no version of `{candidate}` matches {}",
                spec.version
                    .as_deref()
                    .unwrap_or("the latest stable release")
            ));
            continue;
        };
        let download_url = format!(
            "{registry}/api/v1/packages/{}/{}/download",
            encode_segment(candidate),
            encode_segment(&version)
        );
        let (status, bytes) = get(&download_url)?;
        if status < 200 || status >= 300 {
            last_error = Some(format!(
                "registry returned HTTP {status} downloading `{candidate}` {version}"
            ));
            continue;
        }
        let reader = PackageReader::from_bytes(bytes.clone())
            .map_err(|error| format!("downloaded package `{candidate}` is invalid: {error}"))?;
        reader.validate().map_err(|error| {
            format!("downloaded package `{candidate}` failed verification: {error}")
        })?;
        cache_downloaded(
            root,
            candidate,
            &version,
            &reader.manifest().package.name,
            &bytes,
        );
        return Ok(reader);
    }
    Err(last_error.unwrap_or_else(|| {
        format!(
            "package `{name}` was not found in registry `{registry}` (tried {})",
            candidates.join(", ")
        )
    }))
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn pick_version(detail: &serde_json::Value, requirement: Option<&str>) -> Option<String> {
    if let Some(requirement) = requirement.filter(|text| is_exact_version(text)) {
        return Some(requirement.trim().to_string());
    }
    let versions = detail.get("all_versions")?.as_array()?;
    let mut candidates: Vec<String> = Vec::new();
    for entry in versions {
        let Some(version) = entry.get("version").and_then(|value| value.as_str()) else {
            continue;
        };
        let yanked = entry
            .get("yanked")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        if yanked {
            continue;
        }
        if version.contains('-') && requirement.is_none() {
            continue;
        }
        if version_matches(version, requirement) {
            candidates.push(version.to_string());
        }
    }
    if candidates.is_empty() && requirement.is_none() {
        for entry in versions {
            let Some(version) = entry.get("version").and_then(|value| value.as_str()) else {
                continue;
            };
            let yanked = entry
                .get("yanked")
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            if !yanked {
                candidates.push(version.to_string());
            }
        }
    }
    candidates.sort_by(|left, right| version_key(left).cmp(&version_key(right)));
    candidates.pop()
}

fn cache_downloaded(root: &Path, candidate: &str, version: &str, package_name: &str, bytes: &[u8]) {
    let project = root.join(".morrow/packages");
    if std::fs::create_dir_all(&project).is_ok() {
        let _ = std::fs::write(
            project.join(format!("{}.mpk", cache_stem(package_name))),
            bytes,
        );
        let _ = std::fs::write(
            project.join(format!("{}.mpk", cache_stem(candidate))),
            bytes,
        );
    }
    let global = cache_root().join("packages");
    if std::fs::create_dir_all(&global).is_ok() {
        let _ = std::fs::write(
            global.join(format!("{}-{version}.mpk", cache_stem(package_name))),
            bytes,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_package::PackageBuilder;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp_project(tag: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("morrow-lsp-project-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }

    fn write_c_raylib(dep: &Path) {
        write(
            &dep.join("morrow.toml"),
            r#"[package]
name = "raylib"
version = "0.1.0"
kind = "native-library"
"#,
        );
        write(
            &dep.join("headers/raylib.h"),
            r#"#ifndef RAYLIB_H
#define RAYLIB_H
typedef struct Vector2 {
    float x;
    float y;
} Vector2;
typedef enum {
    KEY_ESCAPE = 256,
} Key;
typedef struct Color {
    unsigned char r;
    unsigned char g;
    unsigned char b;
    unsigned char a;
} Color;
#define LIGHTGRAY CLITERAL(Color){ 200, 200, 200, 255 }
// Initializes the window.
RLAPI void InitWindow(int width, int height, const char *title);
RLAPI float Vector2Distance(Vector2 v1, Vector2 v2);
#endif
"#,
        );
    }

    fn write_native_shapes(dep: &Path) {
        write(
            &dep.join("morrow.toml"),
            r#"[package]
name = "shapes"
version = "0.1.0"
kind = "library"
"#,
        );
        write(
            &dep.join("src/lib.morrow"),
            r#"/** Width and height of a rectangle. */
pub type Rect = { w: Float, h: Float }

pub extend Rect {
    /** Area of the rectangle. */
    pub fn area(self: view Rect) -> Float = self.w * self.h
}

/** Version number. */
pub const VERSION: Int = 2

/** Adds two values. */
pub fn twice(value: Float) -> Float = value * 2.0
"#,
        );
    }

    #[test]
    fn version_requirements_are_understood() {
        assert!(version_matches("0.1.5", Some("^0.1")));
        assert!(!version_matches("0.2.0", Some("^0.1")));
        assert!(version_matches("1.2.3", Some("~1.2")));
        assert!(version_matches("2.0.0", Some(">=1.0")));
        assert!(version_matches("1.0.0", Some("=1.0.0")));
    }

    #[test]
    fn loads_c_and_native_path_dependencies_with_symbols() {
        let root = temp_project("paths");
        write_c_raylib(&root.join("libs/raylib"));
        write_native_shapes(&root.join("libs/shapes"));
        write(
            &root.join("morrow.toml"),
            r#"[package]
name = "demo"
version = "0.1.0"
kind = "application"

[dependencies]
raylib = { path = "libs/raylib" }
shapes = { path = "libs/shapes" }
"#,
        );
        let project = Project::load(&root);
        assert!(project.warnings.is_empty(), "{:?}", project.warnings);

        let raylib = project
            .modules
            .iter()
            .find(|module| module.matches("raylib"))
            .expect("raylib module");
        let items = &raylib.symbols.items;
        let init = items
            .iter()
            .find(|symbol| symbol.name == "InitWindow")
            .expect("InitWindow");
        assert_eq!(init.kind, crate::symbols::SymbolKind::Function);
        assert!(init.detail.contains("width: Int"), "{}", init.detail);
        assert!(init.detail.contains("height: Int"), "{}", init.detail);
        assert!(init.detail.contains("title: Text"), "{}", init.detail);
        let doc = init.doc.as_deref().unwrap_or_default();
        assert!(doc.contains("Initializes the window"), "{doc}");
        assert!(items
            .iter()
            .any(|symbol| symbol.name == "Vector2"
                && symbol.kind == crate::symbols::SymbolKind::Type));
        assert!(items
            .iter()
            .any(|symbol| symbol.name == "x" && symbol.container.as_deref() == Some("Vector2")));
        assert!(items
            .iter()
            .any(|symbol| symbol.name == "y" && symbol.container.as_deref() == Some("Vector2")));
        assert!(items
            .iter()
            .any(|symbol| symbol.name == "Key" && symbol.kind == crate::symbols::SymbolKind::Type));
        assert!(items.iter().any(|symbol| symbol.name == "KEY_ESCAPE"
            && symbol.kind == crate::symbols::SymbolKind::Constant));
        assert!(items.iter().any(|symbol| symbol.name == "LIGHTGRAY"
            && symbol.kind == crate::symbols::SymbolKind::Constant));

        let shapes = project
            .modules
            .iter()
            .find(|module| module.matches("shapes"))
            .expect("shapes module");
        let items = &shapes.symbols.items;
        let rect = items
            .iter()
            .find(|symbol| symbol.name == "Rect")
            .expect("Rect type");
        assert!(rect.detail.contains("w: Float"), "{}", rect.detail);
        assert!(rect
            .doc
            .as_deref()
            .unwrap_or_default()
            .contains("Width and height"));
        let area = items
            .iter()
            .find(|symbol| symbol.name == "area")
            .expect("Rect.area method");
        assert_eq!(area.kind, crate::symbols::SymbolKind::Method);
        assert_eq!(area.container.as_deref(), Some("Rect"));
        assert!(area
            .doc
            .as_deref()
            .unwrap_or_default()
            .contains("Area of the rectangle"));
        assert!(items.iter().any(|symbol| symbol.name == "VERSION"
            && symbol
                .doc
                .as_deref()
                .unwrap_or_default()
                .contains("Version number")));
        assert!(items
            .iter()
            .any(|symbol| symbol.name == "twice"
                && symbol.kind == crate::symbols::SymbolKind::Function));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn downloads_from_registry_caches_and_uses_cache_offline() {
        let root = temp_project("registry");
        let package = format!("fixturelib{}", std::process::id());
        let manifest = PackageManifest::parse(&format!(
            "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nkind = \"native-library\"\n"
        ))
        .unwrap();
        let mut builder = PackageBuilder::new(manifest);
        builder.add_bytes(
            "headers/fixturelib.h",
            b"RLAPI void FixtureOpen(int width); // Opens a fixture.\n".to_vec(),
        );
        let mpk = temp_project("registry-build").join("fixturelib-0.1.0.mpk");
        builder.write(&mpk).unwrap();
        let mpk_bytes = std::fs::read(&mpk).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut served = 0usize;
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buffer = [0u8; 4096];
                let size = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..size]);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: Vec<u8> = if path.ends_with("/download") {
                    mpk_bytes.clone()
                } else {
                    br#"{"all_versions":[{"version":"0.1.0","yanked":false}]}"#.to_vec()
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
                served += 1;
            }
            served
        });

        write(
            &root.join("morrow.toml"),
            &format!(
                r#"[package]
name = "demo"
version = "0.1.0"
kind = "application"

[dependencies]
{package} = {{ registry = "http://{address}" }}
"#
            ),
        );
        let project = Project::load(&root);
        assert_eq!(server.join().unwrap(), 2);
        assert!(project.warnings.is_empty(), "{:?}", project.warnings);
        let module = project
            .modules
            .iter()
            .find(|module| module.matches(&package))
            .expect("downloaded fixturelib module");
        assert!(module
            .symbols
            .items
            .iter()
            .any(|symbol| symbol.name == "FixtureOpen"));
        assert!(root
            .join(format!(".morrow/packages/{package}.mpk"))
            .is_file());

        // With the registry unreachable, the cached MPK still loads.
        write(
            &root.join("morrow.toml"),
            &format!(
                r#"[package]
name = "demo"
version = "0.1.0"
kind = "application"

[dependencies]
{package} = {{ registry = "http://127.0.0.1:1" }}
"#
            ),
        );
        let cached = Project::load(&root);
        assert!(cached.warnings.is_empty(), "{:?}", cached.warnings);
        assert!(cached.modules.iter().any(|module| module.matches(&package)));

        let _ = std::fs::remove_file(
            cache_root()
                .join("packages")
                .join(format!("{package}-0.1.0.mpk")),
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
