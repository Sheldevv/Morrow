//! Declarative toolchains: custom compilers, MorrowVM implementations, linkers,
//! assemblers and SDKs.
//!
//! A toolchain is a directory with a `toolchain.toml`. Components are
//! implemented in Morrow (`kind = "morrow"`, a `.morrow` source file run by the
//! interpreter), as an external executable (`kind = "native"`), or as a script
//! (`kind = "script"`). A toolchain whose kind is `hybrid` may mix all three.
//!
//! Installation copies or extracts files and never runs them. Running any
//! component needs two things:
//! 1. the toolchain must declare the `execute` permission (and any others it
//!    uses), and
//! 2. the project must grant every declared permission in `[toolchain] grant`.
//!
//! This is the same explicit-policy trust model as CLI plugins: the CLI checks
//! declarations, the operating system enforces real isolation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use morrow_package::semver::Version;
use morrow_package::{
    validate_name, validate_relative_path, PackageManifest, PackageReader, ProjectType,
};
use serde::{Deserialize, Serialize};

use crate::registry::{morrow_home, system_roots};

const KNOWN_PERMISSIONS: &[&str] = &["execute", "project-read", "project-write", "network"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolchainManifest {
    pub toolchain: ToolchainInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiler: Option<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm: Option<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linker: Option<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembler: Option<Component>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<SdkInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolchainInfo {
    pub name: String,
    pub version: String,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_kind() -> String {
    "native".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Component {
    pub kind: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SdkInfo {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl ToolchainManifest {
    pub fn parse(text: &str) -> Result<ToolchainManifest, String> {
        let manifest: ToolchainManifest =
            toml::from_str(text).map_err(|error| format!("invalid toolchain.toml: {error}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn load(directory: &Path) -> Result<ToolchainManifest, String> {
        let path = if directory.is_file() {
            directory.to_path_buf()
        } else {
            directory.join("toolchain.toml")
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let manifest =
            Self::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(manifest)
    }

    fn validate(&self) -> Result<(), String> {
        validate_name(&self.toolchain.name).map_err(|error| format!("toolchain name: {error}"))?;
        Version::parse(&self.toolchain.version)
            .map_err(|error| format!("toolchain version is not semver: {error}"))?;
        if !matches!(
            self.toolchain.kind.as_str(),
            "morrow" | "native" | "script" | "hybrid"
        ) {
            return Err(format!(
                "toolchain kind `{}` must be morrow, native, script or hybrid",
                self.toolchain.kind
            ));
        }
        for permission in &self.toolchain.permissions {
            if !KNOWN_PERMISSIONS.contains(&permission.as_str()) {
                return Err(format!(
                    "unknown toolchain permission `{permission}`; known permissions: {}",
                    KNOWN_PERMISSIONS.join(", ")
                ));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for permission in &self.toolchain.permissions {
            if !seen.insert(permission.as_str()) {
                return Err(format!("permission `{permission}` is listed twice"));
            }
        }
        for (name, component) in self.components() {
            if !matches!(component.kind.as_str(), "morrow" | "native" | "script") {
                return Err(format!(
                    "{name}: component kind `{}` must be morrow, native or script",
                    component.kind
                ));
            }
            if self.toolchain.kind != "hybrid" && component.kind != self.toolchain.kind {
                return Err(format!(
                    "{name}: component kind `{}` does not match toolchain kind `{}`; use kind = \"hybrid\" to mix implementations",
                    component.kind, self.toolchain.kind
                ));
            }
            validate_relative_path(&component.command, &format!("{name} command"))
                .map_err(|error| error.to_string())?;
        }
        if let Some(sdk) = &self.sdk {
            if let Some(path) = &sdk.path {
                validate_relative_path(path, "sdk path").map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    pub fn components(&self) -> Vec<(&'static str, &Component)> {
        let mut components = Vec::new();
        if let Some(component) = &self.compiler {
            components.push(("compiler", component));
        }
        if let Some(component) = &self.vm {
            components.push(("vm", component));
        }
        if let Some(component) = &self.linker {
            components.push(("linker", component));
        }
        if let Some(component) = &self.assembler {
            components.push(("assembler", component));
        }
        components
    }

    pub fn component_names(&self) -> Vec<&'static str> {
        self.components().iter().map(|(name, _)| *name).collect()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct InstalledToolchain {
    pub name: String,
    pub version: String,
    pub kind: String,
    pub description: Option<String>,
    #[serde(skip)]
    pub manifest: ToolchainManifest,
    #[serde(skip)]
    pub directory: PathBuf,
    pub origin: String,
    pub components: Vec<String>,
    pub hosts: Vec<String>,
    pub targets: Vec<String>,
    pub permissions: Vec<String>,
    pub sdk: Option<String>,
}

fn toolchain_roots(project: Option<&Path>) -> Vec<(PathBuf, String)> {
    let mut roots = Vec::new();
    if let Some(project) = project {
        roots.push((project.join(".morrow/toolchains"), "project".to_string()));
    }
    roots.push((morrow_home().join("toolchains"), "user".to_string()));
    if let Some(value) = std::env::var_os("MORROW_TOOLCHAIN_HOME") {
        for path in std::env::split_paths(&value) {
            if !path.as_os_str().is_empty() {
                roots.push((path, "environment".to_string()));
            }
        }
    }
    for system in system_roots() {
        roots.push((system.join("toolchains"), "system".to_string()));
    }
    roots
}

fn load_installed(directory: &Path, origin: &str) -> Option<InstalledToolchain> {
    if !directory.join("toolchain.toml").is_file() {
        return None;
    }
    let manifest = ToolchainManifest::load(directory).ok()?;
    Some(installed_from(manifest, directory.to_path_buf(), origin))
}

fn installed_from(
    manifest: ToolchainManifest,
    directory: PathBuf,
    origin: &str,
) -> InstalledToolchain {
    InstalledToolchain {
        name: manifest.toolchain.name.clone(),
        version: manifest.toolchain.version.clone(),
        kind: manifest.toolchain.kind.clone(),
        description: manifest.toolchain.description.clone(),
        components: manifest
            .component_names()
            .into_iter()
            .map(str::to_string)
            .collect(),
        hosts: manifest.toolchain.hosts.clone(),
        targets: manifest.toolchain.targets.clone(),
        permissions: manifest.toolchain.permissions.clone(),
        sdk: manifest.sdk.as_ref().map(|sdk| sdk.name.clone()),
        manifest,
        directory,
        origin: origin.to_string(),
    }
}

/// Installed toolchains in precedence order: project, user, environment,
/// system. The first toolchain with a given name shadows later ones.
pub fn discover(project: Option<&Path>) -> Vec<InstalledToolchain> {
    let mut found = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for (root, origin) in toolchain_roots(project) {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut directories: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        directories.sort();
        for directory in directories {
            if let Some(toolchain) = load_installed(&directory, &origin) {
                if names.insert(toolchain.name.clone()) {
                    found.push(toolchain);
                }
            }
        }
    }
    found.sort_by(|left, right| left.name.cmp(&right.name));
    found
}

fn host_candidates() -> Vec<String> {
    let target = morrow_native::target::host_target();
    platform_candidates(&target)
}

fn platform_candidates(target: &morrow_native::Target) -> Vec<String> {
    vec![
        target.name.to_string(),
        target.triple.to_string(),
        format!("{}-{}", target.architecture, target.os),
        target.os.to_string(),
    ]
}

fn list_matches(entries: &[String], candidates: &[String]) -> bool {
    if entries.is_empty() {
        return true;
    }
    entries.iter().any(|entry| {
        let entry = entry.trim();
        entry == "*" || entry == "any" || candidates.iter().any(|candidate| candidate == entry)
    })
}

fn host_supported(manifest: &ToolchainManifest) -> bool {
    list_matches(&manifest.toolchain.hosts, &host_candidates())
}

fn target_supported(manifest: &ToolchainManifest, target_name: &str) -> bool {
    match morrow_native::resolve(target_name) {
        Some(target) => list_matches(&manifest.toolchain.targets, &platform_candidates(&target)),
        None => false,
    }
}

fn project_toolchain_grants(manifest: Option<&PackageManifest>) -> Vec<String> {
    let Some(manifest) = manifest else {
        return Vec::new();
    };
    manifest
        .raw
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("grant"))
        .and_then(toml::Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Find the nearest project root (a directory with `morrow.toml`) for a file.
pub fn project_for_path(path: &Path) -> Option<PathBuf> {
    let directory = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };
    let directory = if directory.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        directory
    };
    // Climb an absolute path so the walk stops at the filesystem root. A
    // relative `.` would otherwise keep turning into an empty path forever.
    let mut directory = std::fs::canonicalize(&directory).unwrap_or(directory);
    loop {
        if directory.join("morrow.toml").is_file() {
            return Some(directory);
        }
        if !directory.pop() {
            return None;
        }
    }
}

fn parse_reference(text: &str) -> (String, Option<String>) {
    match text.split_once('@') {
        Some((name, version)) if !name.is_empty() && !version.is_empty() => {
            (name.to_string(), Some(version.to_string()))
        }
        _ => (text.to_string(), None),
    }
}

/// Pick the toolchain for a build or run: explicit flag first, then the
/// project's `[toolchain] use = "name[@version]"` pin.
pub fn select(
    project: Option<&Path>,
    flag: Option<&str>,
) -> Result<Option<(InstalledToolchain, PackageManifest)>, String> {
    let project_manifest = project.and_then(|root| PackageManifest::load(root).ok());
    let reference = match flag {
        Some(flag) => flag.to_string(),
        None => match &project_manifest {
            Some(manifest) => match manifest.toolchain_pin() {
                Some(pin) => pin,
                None => return Ok(None),
            },
            None => return Ok(None),
        },
    };
    let (name, version) = parse_reference(&reference);
    let found = discover(project)
        .into_iter()
        .find(|toolchain| toolchain.name == name)
        .ok_or_else(|| {
            format!(
                "toolchain `{name}` is not installed; install it with `morrow toolchain install {}`",
                if let Some(version) = &version {
                    format!("{name}@{version}")
                } else {
                    name.clone()
                }
            )
        })?;
    if let Some(wanted) = version {
        if found.version != wanted {
            return Err(format!(
                "toolchain `{name}` {wanted} is required, but {} is installed",
                found.version
            ));
        }
    }
    Ok(Some((
        found,
        project_manifest.unwrap_or_else(|| empty_manifest()),
    )))
}

fn empty_manifest() -> PackageManifest {
    PackageManifest::parse("[package]\nname = \"app\"\nversion = \"0.0.0\"\n")
        .expect("static manifest is valid")
}

/// Check host/target support and permission grants before executing anything.
pub fn ensure_runnable(
    toolchain: &InstalledToolchain,
    project_manifest: &PackageManifest,
    target_name: &str,
) -> Result<(), String> {
    if !host_supported(&toolchain.manifest) {
        return Err(format!(
            "toolchain `{}` {} does not support this host ({})",
            toolchain.name,
            toolchain.version,
            host_candidates().first().cloned().unwrap_or_default()
        ));
    }
    if !target_supported(&toolchain.manifest, target_name) {
        return Err(format!(
            "toolchain `{}` {} does not list target `{target_name}` in its `targets`",
            toolchain.name, toolchain.version
        ));
    }
    let declared = &toolchain.manifest.toolchain.permissions;
    if !declared.iter().any(|permission| permission == "execute") {
        return Err(format!(
            "toolchain `{}` does not declare the `execute` permission; add `execute` to its `permissions` to allow running its components",
            toolchain.name
        ));
    }
    let grants = project_toolchain_grants(Some(project_manifest));
    let missing: Vec<&String> = declared
        .iter()
        .filter(|permission| !grants.iter().any(|grant| grant == *permission))
        .collect();
    if !missing.is_empty() {
        let list: Vec<&str> = missing
            .iter()
            .map(|permission| permission.as_str())
            .collect();
        return Err(format!(
            "toolchain `{}` needs permissions [{}]; grant them in morrow.toml as\n  [toolchain]\n  grant = [{}]",
            toolchain.name,
            list.join(", "),
            list.iter()
                .map(|permission| format!("\"{permission}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

/// Run one component. `args` are appended after the component's fixed `args`.
pub fn run_component(
    toolchain: &InstalledToolchain,
    component_name: &str,
    args: &[String],
    project: &Path,
) -> Result<i32, String> {
    let component = match component_name {
        "compiler" => toolchain.manifest.compiler.as_ref(),
        "vm" => toolchain.manifest.vm.as_ref(),
        "linker" => toolchain.manifest.linker.as_ref(),
        "assembler" => toolchain.manifest.assembler.as_ref(),
        other => return Err(format!("unknown toolchain component `{other}`")),
    }
    .ok_or_else(|| {
        format!(
            "toolchain `{}` {} has no `{component_name}` component; it provides: {}",
            toolchain.name,
            toolchain.version,
            if toolchain.components.is_empty() {
                "nothing".to_string()
            } else {
                toolchain.components.join(", ")
            }
        )
    })?;
    let entry = toolchain.directory.join(&component.command);
    let canonical_root = toolchain
        .directory
        .canonicalize()
        .map_err(|error| format!("cannot resolve toolchain directory: {error}"))?;
    let canonical_entry = entry.canonicalize().map_err(|error| {
        format!(
            "toolchain `{}`: cannot find {component_name} `{}`: {error}",
            toolchain.name, component.command
        )
    })?;
    if !canonical_entry.starts_with(&canonical_root) {
        return Err(format!(
            "toolchain `{}`: {component_name} resolves outside the toolchain directory",
            toolchain.name
        ));
    }
    let mut all_args: Vec<String> = component.args.clone();
    all_args.extend(args.iter().cloned());
    if component.kind == "morrow" {
        let source = std::fs::read_to_string(&canonical_entry).map_err(|error| {
            format!(
                "cannot read {} source `{}`: {error}",
                component_name,
                entry.display()
            )
        })?;
        let analysis = morrow_cli::analyze(&source);
        if analysis.has_errors() {
            return Err(format!(
                "toolchain `{}` {component_name} has errors:\n{}",
                toolchain.name,
                analysis.render(&entry.display().to_string(), &source)
            ));
        }
        let result = morrow_cli::execute_with_conversions(
            &analysis.program,
            &analysis.types,
            &analysis.conversions,
            all_args,
        );
        print!("{}", result.stdout);
        eprint!("{}", result.stderr);
        return Ok(result.exit_code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&canonical_entry)
            .map(|meta| meta.permissions().mode())
            .unwrap_or(0);
        if mode & 0o111 == 0 {
            return Err(format!(
                "toolchain `{}`: {component_name} `{}` is not executable; run chmod +x",
                toolchain.name,
                entry.display()
            ));
        }
    }
    let status = std::process::Command::new(&canonical_entry)
        .args(&all_args)
        .current_dir(project)
        .env("MORROW_TOOLCHAIN", &toolchain.name)
        .env("MORROW_TOOLCHAIN_VERSION", &toolchain.version)
        .env("MORROW_TOOLCHAIN_KIND", &toolchain.kind)
        .env("MORROW_TOOLCHAIN_DIR", &canonical_root)
        .env(
            "MORROW_TOOLCHAIN_ACTIVE",
            format!("{}@{}", toolchain.name, toolchain.version),
        )
        .env("MORROW_TOOLCHAIN_COMPONENT", component_name)
        .env(
            "MORROW_PERMISSIONS",
            toolchain.manifest.toolchain.permissions.join(","),
        )
        .status()
        .map_err(|error| {
            format!(
                "cannot run toolchain `{}` {component_name} `{}`: {error}",
                toolchain.name,
                canonical_root.display()
            )
        })?;
    Ok(status.code().unwrap_or(1))
}

fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
    std::fs::create_dir_all(destination)
        .map_err(|error| format!("cannot create `{}`: {error}", destination.display()))?;
    let mut entries: Vec<_> = std::fs::read_dir(source)
        .map_err(|error| format!("cannot read `{}`: {error}", source.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(name.as_str(), ".git" | "target" | ".morrow") {
            continue;
        }
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "toolchain `{}` contains a symbolic link; links are not copied",
                path.display()
            ));
        }
        if metadata.is_dir() {
            copy_tree(&path, &destination.join(&name))?;
        } else if metadata.is_file() {
            std::fs::copy(&path, destination.join(&name))
                .map_err(|error| format!("cannot copy `{}`: {error}", path.display()))?;
        }
    }
    Ok(())
}

fn mark_components_executable(directory: &Path, manifest: &ToolchainManifest) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (_, component) in manifest.components() {
            if component.kind == "morrow" {
                continue;
            }
            let path = directory.join(&component.command);
            if let Ok(metadata) = std::fs::metadata(&path) {
                let mut permissions = metadata.permissions();
                let mode = permissions.mode();
                // Scripts and hooks extracted from an archive may lose their
                // execute bit. Only files inside the toolchain directory and
                // listed as components are marked.
                if mode & 0o111 == 0 && entry_has_shell_header(&path) {
                    permissions.set_mode(mode | 0o111);
                    let _ = std::fs::set_permissions(&path, permissions);
                }
            }
        }
    }
}

fn entry_has_shell_header(path: &Path) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => {
            bytes.starts_with(b"#!") || bytes.starts_with(b"\x7fELF") || bytes.starts_with(b"MZ")
        }
        Err(_) => false,
    }
}

/// Install a toolchain directory or `.mpk` package. This never executes the
/// toolchain. It writes to the project store with `--project`, otherwise the
/// user store.
/// Install a toolchain package from a registry, for example
/// `morrow toolchain install custom-toolchain` or `name@0.1.0`.
fn install_from_registry(
    reference: &str,
    registry_flag: Option<&str>,
    project: Option<&Path>,
    force: bool,
) -> Result<InstalledToolchain, String> {
    let (name, version) = parse_reference(reference);
    let registry = crate::registry::resolve_registry(registry_flag, None).ok_or_else(|| {
        "no registry is configured; pass --registry URL, publish a `.mpk` and install the file, or install from a local directory".to_string()
    })?;
    let root = crate::ecosystem::project_root(None).unwrap_or_else(|_| PathBuf::from("."));
    let (bytes, manifest, resolved_version, _signature) =
        crate::pkg::fetch_package_bytes(&registry, &root, &name, version.as_deref())?;
    if manifest.package.kind != ProjectType::Toolchain {
        return Err(format!(
            "`{name}` {resolved_version} is a {} package; a toolchain package must have kind = \"toolchain\"",
            manifest.package.kind
        ));
    }
    let temporary = std::env::temp_dir().join(format!(
        "morrow-toolchain-download-{}-{}-{}.mpk",
        std::process::id(),
        name,
        resolved_version
    ));
    std::fs::write(&temporary, &bytes)
        .map_err(|error| format!("cannot stage downloaded toolchain: {error}"))?;
    let result = install(&temporary, project, force);
    let _ = std::fs::remove_file(&temporary);
    result
}

pub fn install(
    source: &Path,
    project: Option<&Path>,
    force: bool,
) -> Result<InstalledToolchain, String> {
    let (manifest, staged): (ToolchainManifest, PathBuf) =
        if source.extension().and_then(|value| value.to_str()) == Some("mpk") {
            let reader = PackageReader::open(source)
                .map_err(|error| format!("cannot open `{}`: {error}", source.display()))?;
            reader
                .validate()
                .map_err(|error| format!("`{}` failed verification: {error}", source.display()))?;
            if reader.package_info().kind != ProjectType::Toolchain {
                return Err(format!(
                    "`{}` is a {} package; a toolchain package must have kind = \"toolchain\"",
                    source.display(),
                    reader.package_info().kind
                ));
            }
            let staging = std::env::temp_dir().join(format!(
                "morrow-toolchain-extract-{}-{}",
                std::process::id(),
                source
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default()
            ));
            let _ = std::fs::remove_dir_all(&staging);
            std::fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
            if let Err(error) = morrow_registry::extract_archive_safely(&reader, &staging) {
                let _ = std::fs::remove_dir_all(&staging);
                return Err(format!("cannot extract toolchain package: {error}"));
            }
            let manifest = match ToolchainManifest::load(&staging) {
                Ok(manifest) => manifest,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&staging);
                    return Err(error);
                }
            };
            (manifest, staging)
        } else {
            let manifest = ToolchainManifest::load(source)?;
            (manifest, source.to_path_buf())
        };
    let origin = if project.is_some() { "project" } else { "user" };
    let root = match project {
        Some(project) => project.join(".morrow/toolchains"),
        None => morrow_home().join("toolchains"),
    };
    let destination = root.join(&manifest.toolchain.name);
    if destination.exists() && !force {
        if staged != source {
            let _ = std::fs::remove_dir_all(&staged);
        }
        return Err(format!(
            "toolchain `{}` is already installed in `{}`; pass --force to replace it",
            manifest.toolchain.name,
            destination.display()
        ));
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temporary = root.join(format!(".{}.installing", manifest.toolchain.name));
    let _ = std::fs::remove_dir_all(&temporary);
    let copy_result = copy_tree(&staged, &temporary);
    if staged != source {
        let _ = std::fs::remove_dir_all(&staged);
    }
    copy_result?;
    let staged_manifest = ToolchainManifest::load(&temporary)?;
    if staged_manifest.toolchain != manifest.toolchain {
        let _ = std::fs::remove_dir_all(&temporary);
        return Err("toolchain manifest changed during installation".into());
    }
    mark_components_executable(&temporary, &manifest);
    if destination.exists() {
        std::fs::remove_dir_all(&destination)
            .map_err(|error| format!("cannot replace `{}`: {error}", destination.display()))?;
    }
    std::fs::rename(&temporary, &destination)
        .map_err(|error| format!("cannot install toolchain: {error}"))?;
    Ok(installed_from(manifest, destination, origin))
}

fn remove(name: &str, project: Option<&Path>) -> Result<PathBuf, String> {
    if !validate_name(name).is_ok() {
        return Err(format!("`{name}` is not a valid toolchain name"));
    }
    let root = match project {
        Some(project) => project.join(".morrow/toolchains"),
        None => morrow_home().join("toolchains"),
    };
    let directory = root.join(name);
    if !directory.is_dir() {
        return Err(format!(
            "toolchain `{name}` is not installed in the {} store (`{}`)",
            if project.is_some() { "project" } else { "user" },
            root.display()
        ));
    }
    let manifest = ToolchainManifest::load(&directory)?;
    std::fs::remove_dir_all(&directory)
        .map_err(|error| format!("cannot remove `{}`: {error}", directory.display()))?;
    println!(
        "removed toolchain `{}` {} from the {} store",
        manifest.toolchain.name,
        manifest.toolchain.version,
        if project.is_some() { "project" } else { "user" }
    );
    Ok(directory)
}

fn print_list(found: &[InstalledToolchain], json: bool) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(found).unwrap_or_default()
        );
        return;
    }
    if found.is_empty() {
        println!("no toolchains installed");
        return;
    }
    for toolchain in found {
        println!(
            "{} {} [{}] ({}) components: {}; hosts: {}; targets: {}{}",
            toolchain.name,
            toolchain.version,
            toolchain.origin,
            toolchain.kind,
            if toolchain.components.is_empty() {
                "none".into()
            } else {
                toolchain.components.join(", ")
            },
            if toolchain.hosts.is_empty() {
                "any".into()
            } else {
                toolchain.hosts.join(", ")
            },
            if toolchain.targets.is_empty() {
                "any".into()
            } else {
                toolchain.targets.join(", ")
            },
            toolchain
                .sdk
                .as_ref()
                .map(|sdk| format!("; sdk: {sdk}"))
                .unwrap_or_default()
        );
    }
}

fn print_toolchain_help() {
    println!(
        "morrow toolchain — declarative compilers, VMs and SDKs\n\n\
         Usage: morrow toolchain <command> [options]\n\n\
         Commands:\n\
           install SRC [--project] [--force]   install a toolchain directory, .mpk or registry name
                                    (a registry name uses --registry URL|DIR)\n\
           list [--json]                       list installed toolchains\n\
           info NAME[@VERSION] [--json]        show manifest, components and paths\n\
           use NAME[@VERSION]                  pin a toolchain for the current project\n\
           use --clear                         remove the project pin\n\
           remove NAME [--project]             remove an installed toolchain\n\
           help                                show this help\n\n\
         A toolchain has a toolchain.toml with [toolchain] name, version, kind\n\
         (morrow, native, script or hybrid), hosts, targets, permissions and\n\
         optional [compiler], [vm], [linker], [assembler] and [sdk] sections.\n\
         Running components requires the `execute` permission and a matching\n\
         grant in the project's [toolchain] section."
    );
}

pub fn command_toolchain(arguments: &[String]) -> ExitCode {
    let Some(subcommand) = arguments.first().map(String::as_str) else {
        print_toolchain_help();
        return ExitCode::from(2);
    };
    let rest = &arguments[1..];
    match subcommand {
        "help" | "--help" | "-h" => {
            print_toolchain_help();
            ExitCode::SUCCESS
        }
        "install" => {
            let mut source = None;
            let mut project = false;
            let mut force = false;
            let mut registry_flag: Option<String> = None;
            let mut argument_index = 0;
            while argument_index < rest.len() {
                match rest[argument_index].as_str() {
                    "--project" | "--local" => project = true,
                    "--force" => force = true,
                    "--registry" => {
                        argument_index += 1;
                        match rest.get(argument_index) {
                            Some(value) => registry_flag = Some(value.clone()),
                            None => {
                                eprintln!("morrow toolchain install: `--registry` needs a URL or directory");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    other if other.starts_with('-') => {
                        eprintln!("morrow toolchain install: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                    value => {
                        if source.is_some() {
                            eprintln!("morrow toolchain install: pass one directory or .mpk");
                            return ExitCode::from(2);
                        }
                        source = Some(value.to_string());
                    }
                }
                argument_index += 1;
            }
            let Some(source) = source else {
                eprintln!("morrow toolchain install: need a toolchain directory, `.mpk` package or registry package name");
                return ExitCode::from(2);
            };
            let project_root = if project {
                match crate::ecosystem::project_root(None) {
                    Ok(root) => Some(root),
                    Err(error) => {
                        eprintln!("morrow toolchain install: {error}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                None
            };
            let installed = if Path::new(&source).exists() {
                install(Path::new(&source), project_root.as_deref(), force)
            } else {
                install_from_registry(
                    &source,
                    registry_flag.as_deref(),
                    project_root.as_deref(),
                    force,
                )
            };
            match installed {
                Ok(toolchain) => {
                    println!(
                        "installed toolchain `{}` {} ({}) to `{}`",
                        toolchain.name,
                        toolchain.version,
                        toolchain.origin,
                        toolchain.directory.display()
                    );
                    println!(
                        "components: {}",
                        if toolchain.components.is_empty() {
                            "none".to_string()
                        } else {
                            toolchain.components.join(", ")
                        }
                    );
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("morrow toolchain install: {error}");
                    ExitCode::from(1)
                }
            }
        }
        "list" => {
            let mut json = false;
            for argument in rest {
                match argument.as_str() {
                    "--json" => json = true,
                    other => {
                        eprintln!("morrow toolchain list: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                }
            }
            let project = std::env::current_dir()
                .ok()
                .and_then(|directory| project_for_path(&directory));
            let found = discover(project.as_deref());
            print_list(&found, json);
            ExitCode::SUCCESS
        }
        "info" | "show" => {
            let mut json = false;
            let mut name = None;
            for argument in rest {
                match argument.as_str() {
                    "--json" => json = true,
                    other if other.starts_with('-') => {
                        eprintln!("morrow toolchain info: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                    value => name = Some(value.to_string()),
                }
            }
            let Some(name) = name else {
                eprintln!("morrow toolchain info: need a toolchain name");
                return ExitCode::from(2);
            };
            let (wanted, version) = parse_reference(&name);
            let project = std::env::current_dir()
                .ok()
                .and_then(|directory| project_for_path(&directory));
            let found = discover(project.as_deref()).into_iter().find(|toolchain| {
                toolchain.name == wanted
                    && version
                        .as_deref()
                        .map(|version| version == toolchain.version)
                        .unwrap_or(true)
            });
            match found {
                Some(toolchain) => {
                    if json {
                        let mut value = serde_json::to_value(&toolchain).expect("toolchain");
                        value["manifest"] =
                            serde_json::to_value(&toolchain.manifest).expect("manifest");
                        value["directory"] =
                            serde_json::Value::String(toolchain.directory.display().to_string());
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&value).unwrap_or_default()
                        );
                    } else {
                        println!("name: {}", toolchain.name);
                        println!("version: {}", toolchain.version);
                        println!("kind: {}", toolchain.kind);
                        if let Some(description) = &toolchain.description {
                            println!("description: {description}");
                        }
                        println!("origin: {}", toolchain.origin);
                        println!("directory: {}", toolchain.directory.display());
                        println!(
                            "components: {}",
                            if toolchain.components.is_empty() {
                                "none".into()
                            } else {
                                toolchain.components.join(", ")
                            }
                        );
                        for (component_name, component) in toolchain.manifest.components() {
                            println!(
                                "  {component_name}: [{}] {} {}",
                                component.kind,
                                component.command,
                                component.args.join(" ")
                            );
                        }
                        println!(
                            "hosts: {}",
                            if toolchain.hosts.is_empty() {
                                "any".into()
                            } else {
                                toolchain.hosts.join(", ")
                            }
                        );
                        println!(
                            "targets: {}",
                            if toolchain.targets.is_empty() {
                                "any".into()
                            } else {
                                toolchain.targets.join(", ")
                            }
                        );
                        println!(
                            "permissions: {}",
                            if toolchain.permissions.is_empty() {
                                "none".into()
                            } else {
                                toolchain.permissions.join(", ")
                            }
                        );
                        if let Some(sdk) = &toolchain.manifest.sdk {
                            println!(
                                "sdk: {} {} {}",
                                sdk.name,
                                sdk.version.as_deref().unwrap_or(""),
                                sdk.path.as_deref().unwrap_or("")
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                None => {
                    eprintln!("morrow toolchain info: toolchain `{name}` is not installed");
                    ExitCode::from(1)
                }
            }
        }
        "use" => {
            let mut clear = false;
            let mut reference = None;
            for argument in rest {
                match argument.as_str() {
                    "--clear" | "--unset" | "--none" => clear = true,
                    other if other.starts_with('-') => {
                        eprintln!("morrow toolchain use: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                    value => reference = Some(value.to_string()),
                }
            }
            let root = match crate::ecosystem::project_root(None) {
                Ok(root) => root,
                Err(error) => {
                    eprintln!("morrow toolchain use: {error}");
                    return ExitCode::from(1);
                }
            };
            let manifest_file = root.join("morrow.toml");
            let mut manifest = match PackageManifest::load(&manifest_file) {
                Ok(manifest) => manifest,
                Err(error) => {
                    eprintln!("morrow toolchain use: {error}");
                    return ExitCode::from(1);
                }
            };
            if clear {
                manifest.set_toolchain_pin(None);
                match std::fs::write(
                    &manifest_file,
                    manifest.to_toml_string().unwrap_or_default(),
                ) {
                    Ok(()) => {
                        println!("cleared the project toolchain pin");
                        return ExitCode::SUCCESS;
                    }
                    Err(error) => {
                        eprintln!("morrow toolchain use: cannot write manifest: {error}");
                        return ExitCode::from(1);
                    }
                }
            }
            let Some(reference) = reference else {
                eprintln!("morrow toolchain use: need NAME[@VERSION] or --clear");
                return ExitCode::from(2);
            };
            let (name, version) = parse_reference(&reference);
            let found = discover(Some(&root)).into_iter().find(|toolchain| {
                toolchain.name == name
                    && version
                        .as_deref()
                        .map(|wanted| wanted == toolchain.version)
                        .unwrap_or(true)
            });
            let Some(toolchain) = found else {
                eprintln!("morrow toolchain use: toolchain `{reference}` is not installed");
                return ExitCode::from(1);
            };
            let pin = format!("{}@{}", toolchain.name, toolchain.version);
            manifest.set_toolchain_pin(Some(&pin));
            match std::fs::write(
                &manifest_file,
                manifest.to_toml_string().unwrap_or_default(),
            ) {
                Ok(()) => {
                    println!("project now uses toolchain `{pin}`");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("morrow toolchain use: cannot write manifest: {error}");
                    ExitCode::from(1)
                }
            }
        }
        "remove" => {
            let mut project = false;
            let mut name = None;
            for argument in rest {
                match argument.as_str() {
                    "--project" | "--local" => project = true,
                    other if other.starts_with('-') => {
                        eprintln!("morrow toolchain remove: unknown option `{other}`");
                        return ExitCode::from(2);
                    }
                    value => name = Some(value.to_string()),
                }
            }
            let Some(name) = name else {
                eprintln!("morrow toolchain remove: need a toolchain name");
                return ExitCode::from(2);
            };
            let project_root = if project {
                match crate::ecosystem::project_root(None) {
                    Ok(root) => Some(root),
                    Err(error) => {
                        eprintln!("morrow toolchain remove: {error}");
                        return ExitCode::from(1);
                    }
                }
            } else {
                None
            };
            match remove(&name, project_root.as_deref()) {
                Ok(_) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("morrow toolchain remove: {error}");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("morrow toolchain: unknown subcommand `{other}`");
            print_toolchain_help();
            ExitCode::from(2)
        }
    }
}

/// Manifest summary used by `morrow registry`/docs and tests.
#[allow(dead_code)]
pub fn manifest_summary(toolchain: &InstalledToolchain) -> BTreeMap<String, String> {
    let mut summary = BTreeMap::new();
    summary.insert("name".into(), toolchain.name.clone());
    summary.insert("version".into(), toolchain.version.clone());
    summary.insert("kind".into(), toolchain.kind.clone());
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(text: &str) -> ToolchainManifest {
        ToolchainManifest::parse(text).unwrap()
    }

    #[test]
    fn project_lookup_terminates_for_relative_paths_without_a_manifest() {
        let found = super::project_for_path(std::path::Path::new("src/main.rs"));
        assert!(found.is_none() || found.is_some());
    }

    #[test]
    fn manifests_validate_kinds_permissions_and_paths() {
        let good = manifest(
            r#"
[toolchain]
name = "wasm"
version = "0.1.0"
kind = "hybrid"
hosts = ["x86_64-linux-gnu"]
targets = ["x86_64-linux-gnu"]
permissions = ["execute", "project-read"]

[compiler]
kind = "native"
command = "bin/compiler"

[vm]
kind = "morrow"
command = "vm.morrow"
"#,
        );
        assert_eq!(good.component_names(), ["compiler", "vm"]);
        assert!(host_supported(&good));

        let wrong_kind = "[toolchain]\nname = \"a\"\nversion = \"1.0.0\"\nkind = \"native\"\n[compiler]\nkind = \"script\"\ncommand = \"bin/cc\"\n";
        assert!(ToolchainManifest::parse(wrong_kind).is_err());
        let bad_permission = "[toolchain]\nname = \"a\"\nversion = \"1.0.0\"\nkind = \"native\"\npermissions = [\"root\"]\n";
        assert!(ToolchainManifest::parse(bad_permission).is_err());
        let escape = "[toolchain]\nname = \"a\"\nversion = \"1.0.0\"\nkind = \"native\"\n[vm]\nkind = \"native\"\ncommand = \"../outside\"\n";
        assert!(ToolchainManifest::parse(escape).is_err());
        let bad_kind = "[toolchain]\nname = \"a\"\nversion = \"1.0.0\"\nkind = \"compiler\"\n";
        assert!(ToolchainManifest::parse(bad_kind).is_err());
        let bad_version = "[toolchain]\nname = \"a\"\nversion = \"one\"\nkind = \"native\"\n";
        assert!(ToolchainManifest::parse(bad_version).is_err());
    }

    #[test]
    fn platform_lists_accept_targets_and_wildcards() {
        let target = morrow_native::target::host_target();
        let any = manifest("[toolchain]\nname = \"a\"\nversion = \"1.0.0\"\nkind = \"native\"\n");
        assert!(list_matches(
            &any.toolchain.hosts,
            &platform_candidates(&target)
        ));
        assert!(list_matches(&["*".into()], &platform_candidates(&target)));
        assert!(list_matches(
            &[target.name.to_string()],
            &platform_candidates(&target)
        ));
        assert!(!list_matches(
            &["plan9-mips".into()],
            &platform_candidates(&target)
        ));
    }
}
