//! Package manager commands: `morrow pkg ...` plus the top-level shortcuts
//! `add`, `remove`, `install`, `update`, `publish` and `search`.
//!
//! Registries can be a local directory of `.mpk` files or an HTTP(S) service
//! that speaks the Morrow registry API. Dependencies can be local paths, git
//! repositories or registry packages; `morrow.lock` pins versions, git commits
//! and SHA-256 hashes so installs are reproducible.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};

use morrow_package::semver::{Version, VersionReq};
use morrow_package::{
    cache_stem, decode_key_file, encode_key_file, generate_seed, public_key_hex, resolve_request,
    sign_package_hash, DependencyRepresentation, DependencySpec, PackageId, PackageManifest,
    PackageReader, PackageSignature, ProjectType,
};

use crate::ecosystem::{build_project_package, load_manifest, manifest_path, project_root};
use crate::registry::DependencyLock;
use crate::registry::{
    archive_sha256, cache_root, forget_login, normalize_registry_url, pick_remote_version,
    remember_login, resolve_dir_request, resolve_registry, resolve_remote_dependency_exact,
    resolve_remote_request, token_for, RegistryRef, RemoteRegistry, ResolvedPackage,
};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fail(command: &str, message: impl std::fmt::Display) -> ExitCode {
    eprintln!("morrow {command}: {message}");
    ExitCode::from(1)
}

fn usage(command: &str, message: impl std::fmt::Display) -> ExitCode {
    eprintln!("morrow {command}: {message}");
    ExitCode::from(2)
}

fn option_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn parse_name_version(text: &str) -> Result<(String, Option<String>), String> {
    let (name, version) = if let Some(rest) = text.strip_prefix('@') {
        // A qualified identity starts with `@`; a trailing `@VERSION` is the
        // second `@` in the text.
        match rest.split_once('@') {
            Some((name, version)) => (format!("@{name}"), Some(version.to_string())),
            None => (text.to_string(), None),
        }
    } else {
        match text.split_once('@') {
            Some((name, version)) => (name.to_string(), Some(version.to_string())),
            None => (text.to_string(), None),
        }
    };
    if let Some(version) = &version {
        if version.is_empty() || name == "@" || name.is_empty() {
            return Err(format!("`{text}` is not NAME or NAME@VERSION"));
        }
    }
    PackageId::parse(&name).map_err(|error| error.to_string())?;
    Ok((name, version))
}

fn resolve_install_name(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
    old_lock: &LockFile,
    registry_flag: Option<&str>,
    offline: bool,
) -> Result<String, String> {
    if spec.path.is_some() || spec.git.is_some() {
        return Ok(name.to_string());
    }
    // A package already locked under an unqualified legacy identity keeps that
    // identity. Adding an official package with the same short name later must
    // not silently rewrite the existing dependency.
    if old_lock.entries.contains_key(name) && !name.starts_with('@') {
        return Ok(name.to_string());
    }
    let registry = resolve_registry(registry_flag, spec.registry.as_deref()).ok_or_else(|| {
        format!(
            "dependency `{name}` has no registry configured; use `--registry URL|DIR`, set MORROW_REGISTRY, or run `morrow login --registry URL --token TOKEN`"
        )
    })?;
    match registry {
        RegistryRef::Dir(directory) => {
            resolve_dir_request(&directory, name).map(|id| id.canonical())
        }
        RegistryRef::Url(url) => {
            if offline {
                resolve_request(name, |candidate| {
                    old_lock.entries.contains_key(candidate)
                        || root
                            .join(".morrow/packages")
                            .join(format!("{}.mpk", cache_stem(candidate)))
                            .is_file()
                })
                .map(|id| id.canonical())
                .map_err(|error| error.to_string())
            } else {
                let remote = RemoteRegistry::new(&url, token_for(&url, None));
                resolve_remote_request(&remote, name).map(|(id, _)| id.canonical())
            }
        }
    }
}

/// Resolve the manifest key to operate on for `remove`. An exact manifest key
/// wins so existing legacy dependencies keep their identity; otherwise an
/// unqualified request can select a unique canonical dependency key.
fn resolve_manifest_dependency_key(
    manifest: &PackageManifest,
    request: &str,
) -> Result<String, String> {
    let id = PackageId::parse(request).map_err(|error| error.to_string())?;
    let exists = |key: &str| {
        manifest.dependencies.contains_key(key) || manifest.dev_dependencies.contains_key(key)
    };
    if id.is_qualified() {
        let canonical = id.canonical();
        if exists(&canonical) {
            return Ok(canonical);
        }
        return Err(format!("`{request}` is not a dependency"));
    }
    if exists(id.name()) {
        return Ok(id.canonical());
    }
    let candidates =
        PackageId::official_candidates(id.name()).map_err(|error| error.to_string())?;
    let present: Vec<String> = candidates
        .iter()
        .map(PackageId::canonical)
        .filter(|candidate| exists(candidate))
        .collect();
    match present.len() {
        0 => Err(format!("`{request}` is not a dependency")),
        1 => Ok(present[0].clone()),
        _ => Err(format!(
            "`{request}` is ambiguous: both {} are dependencies; pass a fully qualified name",
            present
                .iter()
                .map(|candidate| format!("`{candidate}`"))
                .collect::<Vec<_>>()
                .join(" and ")
        )),
    }
}

// ---------------------------------------------------------------------------
// Lockfile
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct LockFile {
    entries: BTreeMap<String, DependencyLock>,
    dev: BTreeSet<String>,
}

fn unquote(value: &str) -> Option<String> {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .map(str::to_string)
}

fn read_lockfile(path: &Path) -> Result<LockFile, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LockFile::default())
        }
        Err(error) => return Err(format!("cannot read `{}`: {error}", path.display())),
    };
    let mut lock = LockFile::default();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut sha256: Option<String> = None;
    let mut source: Option<String> = None;
    let mut commit: Option<String> = None;
    let mut dev = false;
    let flush = |lock: &mut LockFile,
                 name: &mut Option<String>,
                 version: &mut Option<String>,
                 sha256: &mut Option<String>,
                 source: &mut Option<String>,
                 commit: &mut Option<String>,
                 dev: &mut bool|
     -> Result<(), String> {
        let Some(current_name) = name.take() else {
            version.take();
            sha256.take();
            source.take();
            commit.take();
            *dev = false;
            return Ok(());
        };
        let current_version = version
            .take()
            .ok_or_else(|| format!("lockfile entry `{current_name}` has no version"))?;
        let current_sha = sha256
            .take()
            .ok_or_else(|| format!("lockfile entry `{current_name}` has no sha256"))?;
        let current_source = source.take().unwrap_or_else(|| "registry".into());
        lock.entries.insert(
            current_name.clone(),
            DependencyLock {
                version: current_version,
                sha256: current_sha,
                source: current_source,
                commit: commit.take(),
            },
        );
        if *dev {
            lock.dev.insert(current_name);
        }
        *dev = false;
        Ok(())
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == "version = 1" {
            continue;
        }
        if line == "[[package]]" {
            flush(
                &mut lock,
                &mut name,
                &mut version,
                &mut sha256,
                &mut source,
                &mut commit,
                &mut dev,
            )?;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = unquote(value.trim())
            .ok_or_else(|| format!("lockfile has a malformed value for `{key}`"))?;
        match key.trim() {
            "name" => name = Some(value),
            "version" => version = Some(value),
            "sha256" => sha256 = Some(value),
            "source" => source = Some(value),
            "commit" => commit = Some(value),
            "dev" => dev = value == "true",
            _ => {}
        }
    }
    flush(
        &mut lock,
        &mut name,
        &mut version,
        &mut sha256,
        &mut source,
        &mut commit,
        &mut dev,
    )?;
    Ok(lock)
}

fn lockfile_text(lock: &LockFile) -> String {
    let mut text = String::from("version = 1\n");
    for (name, entry) in &lock.entries {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{}\"\nsource = \"{}\"\nsha256 = \"{}\"\n",
            entry.version, entry.source, entry.sha256
        ));
        if let Some(commit) = &entry.commit {
            text.push_str(&format!("commit = \"{commit}\"\n"));
        }
        if lock.dev.contains(name) {
            text.push_str("dev = \"true\"\n");
        }
    }
    text
}

fn write_lockfile(root: &Path, lock: &LockFile) -> Result<(), String> {
    std::fs::write(root.join("morrow.lock"), lockfile_text(lock))
        .map_err(|error| format!("cannot write lockfile: {error}"))
}

// ---------------------------------------------------------------------------
// Resolution helpers
// ---------------------------------------------------------------------------

fn source_for_spec(
    spec: &DependencySpec,
    registry_flag: Option<&str>,
) -> Result<Option<String>, String> {
    if let Some(path) = &spec.path {
        return Ok(Some(format!("path+{}", path.display())));
    }
    if let Some(url) = &spec.git {
        return Ok(Some(format!("git+{url}")));
    }
    match resolve_registry(registry_flag, spec.registry.as_deref()) {
        Some(registry) => Ok(Some(registry.as_source())),
        None => Ok(None),
    }
}

fn resolve_path_dependency(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<ResolvedPackage, String> {
    let path = spec.path.as_ref().expect("path dependency");
    let path = if path.is_absolute() {
        path.clone()
    } else {
        root.join(path)
    };
    let bytes = if path.is_file() {
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let reader = PackageReader::from_bytes(bytes.clone())
            .map_err(|error| format!("dependency `{name}`: {error}"))?;
        reader
            .validate()
            .map_err(|error| format!("dependency `{name}` failed verification: {error}"))?;
        bytes
    } else if path.is_dir() {
        let temp = std::env::temp_dir().join(format!(
            "morrow-path-dep-{}-{}-{}.mpk",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::SeqCst),
            cache_stem(name)
        ));
        let built = build_project_package(&path, Some(&temp), false, 0, seen);
        let bytes = match built {
            Ok((output, _)) => std::fs::read(&output)
                .map_err(|error| format!("cannot read `{}`: {error}", output.display())),
            Err(error) => Err(error),
        };
        let _ = std::fs::remove_file(&temp);
        bytes?
    } else {
        return Err(format!(
            "dependency `{name}` path `{}` is neither a package nor a directory",
            path.display()
        ));
    };
    let reader = PackageReader::from_bytes(bytes.clone())
        .map_err(|error| format!("dependency `{name}`: {error}"))?;
    let manifest = reader.manifest().clone();
    if manifest.package.name != name {
        return Err(format!(
            "dependency `{name}` resolves to package `{}`",
            manifest.package.name
        ));
    }
    let version = Version::parse(&manifest.package.version)
        .map_err(|error| format!("dependency `{name}`: {error}"))?;
    if let Some(requirement) = spec.version.as_deref() {
        let req = VersionReq::parse(requirement).map_err(|error| error.to_string())?;
        if !req.matches(&version) {
            return Err(format!(
                "dependency `{name}` version {} does not satisfy `{requirement}`",
                manifest.package.version
            ));
        }
    }
    Ok(ResolvedPackage {
        sha256: archive_sha256(&bytes),
        version: manifest.package.version.clone(),
        manifest,
        source: format!("path+{}", spec.path.as_ref().unwrap().display()),
        commit: None,
        bytes,
    })
}

fn resolve_dependency_for_install(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
    old_lock: &LockFile,
    registry_flag: Option<&str>,
    offline: bool,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<ResolvedPackage, String> {
    if spec.path.is_some() {
        return resolve_path_dependency(root, name, spec, seen);
    }
    let expected_source = source_for_spec(spec, registry_flag)?.ok_or_else(|| {
        format!(
            "dependency `{name}` has no registry configured; use `--registry URL|DIR`, set MORROW_REGISTRY, or run `morrow login --registry URL --token TOKEN`"
        )
    })?;
    let pin = old_lock
        .entries
        .get(name)
        .filter(|entry| entry.source == expected_source);
    let mut resolved =
        resolve_remote_dependency_exact(root, name, spec, pin, registry_flag, offline)?;
    resolved.source = expected_source;
    Ok(resolved)
}

pub(crate) fn fetch_package_bytes(
    registry: &RegistryRef,
    root: &Path,
    name: &str,
    version: Option<&str>,
) -> Result<(Vec<u8>, PackageManifest, String, Option<PackageSignature>), String> {
    let requirement = version.map(|version| format!("={version}"));
    let spec = DependencySpec {
        version: requirement,
        ..DependencySpec::default()
    };
    let _ = spec;
    match registry {
        RegistryRef::Dir(path) => {
            let resolved = crate::registry::find_dir_package(
                path,
                name,
                version.map(|v| format!("={v}")).as_deref(),
            )?;
            let signature_path = path.join(format!(
                "{}-{}.mpk.sig.json",
                cache_stem(&resolved.manifest.package.name),
                resolved.version
            ));
            let signature = if signature_path.is_file() {
                let text = std::fs::read_to_string(&signature_path).map_err(|error| {
                    format!("cannot read `{}`: {error}", signature_path.display())
                })?;
                let record =
                    PackageSignature::from_json(&text).map_err(|error| error.to_string())?;
                if record.sha256 != resolved.sha256 {
                    return Err("signature does not match the package's sha256".into());
                }
                record.verify().map_err(|error| error.to_string())?;
                Some(record)
            } else {
                None
            };
            Ok((
                resolved.bytes,
                resolved.manifest,
                resolved.version,
                signature,
            ))
        }
        RegistryRef::Url(url) => {
            let remote = RemoteRegistry::new(url, token_for(url, None));
            let (id, _) = resolve_remote_request(&remote, name)?;
            let name = id.canonical();
            let (bytes, headers) = remote.download(&name, version)?;
            let sha = archive_sha256(&bytes);
            if let Some(header) = headers.get("x-checksum-sha256") {
                if header != &sha {
                    return Err(format!(
                        "downloaded archive for `{name}` does not match the registry checksum"
                    ));
                }
            }
            let reader = PackageReader::from_bytes(bytes.clone())
                .map_err(|error| format!("downloaded package `{name}` is invalid: {error}"))?;
            reader.validate().map_err(|error| {
                format!("downloaded package `{name}` failed verification: {error}")
            })?;
            let manifest = reader.manifest().clone();
            if manifest.package.name != name {
                return Err(format!(
                    "registry returned package `{}` for `{name}`",
                    manifest.package.name
                ));
            }
            let resolved_version = manifest.package.version.clone();
            if let Some(wanted) = version {
                if wanted != resolved_version {
                    return Err(format!(
                        "registry returned `{name}` {resolved_version}, expected {wanted}"
                    ));
                }
            }
            let _ = root;
            let signature = match (
                headers.get("x-morrow-public-key"),
                headers.get("x-morrow-signature"),
            ) {
                (Some(public_key), Some(signature)) => {
                    let record = PackageSignature {
                        format: morrow_package::SIGNATURE_FORMAT.to_string(),
                        package: name.clone(),
                        version: resolved_version.clone(),
                        sha256: sha.clone(),
                        public_key: public_key.clone(),
                        signature: signature.clone(),
                        publisher: None,
                        signed_at: None,
                    };
                    record.verify().map_err(|error| {
                        format!("registry signature for `{name}` {resolved_version} is invalid: {error}")
                    })?;
                    Some(record)
                }
                _ => None,
            };
            Ok((bytes, manifest, resolved_version, signature))
        }
    }
}

// ---------------------------------------------------------------------------
// install / add / remove / update
// ---------------------------------------------------------------------------

pub fn command_install(arguments: &[String]) -> ExitCode {
    let mut root_arg = None;
    let mut offline = false;
    let mut registry_flag: Option<String> = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--offline" | "--frozen" => offline = true,
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry_flag = Some(value),
                Err(error) => return usage("install", error),
            },
            other if other.starts_with('-') => {
                return usage("install", format!("unknown option `{other}`"))
            }
            value => {
                if root_arg.is_some() {
                    return usage("install", "pass one project directory");
                }
                root_arg = Some(value.to_string());
            }
        }
        index += 1;
    }
    let root = match project_root(root_arg.as_deref()) {
        Ok(root) => root,
        Err(error) => return usage("install", error),
    };
    let manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("install", error),
    };
    let cache = root.join(".morrow/packages");
    if let Err(error) = std::fs::create_dir_all(&cache) {
        return fail("install", format!("cannot create cache: {error}"));
    }
    let old_lock = match read_lockfile(&root.join("morrow.lock")) {
        Ok(lock) => lock,
        Err(error) => return fail("install", error),
    };
    let mut lock = LockFile::default();
    let mut seen = BTreeSet::new();
    let mut all: Vec<(String, DependencySpec, bool)> = manifest
        .dependencies
        .iter()
        .map(|(name, spec)| (name.clone(), spec.clone(), false))
        .collect();
    for (name, spec) in &manifest.dev_dependencies {
        if !manifest.dependencies.contains_key(name) {
            all.push((name.clone(), spec.clone(), true));
        }
    }
    let mut canonical_sources: BTreeMap<String, String> = BTreeMap::new();
    for (manifest_key, spec, dev) in all {
        let canonical = match resolve_install_name(
            &root,
            &manifest_key,
            &spec,
            &old_lock,
            registry_flag.as_deref(),
            offline,
        ) {
            Ok(name) => name,
            Err(error) => return fail("install", error),
        };
        if let Some(existing) = canonical_sources.get(&canonical) {
            return fail(
                "install",
                format!(
                    "dependencies `{existing}` and `{manifest_key}` both resolve to `{canonical}`; keep one spelling"
                ),
            );
        }
        canonical_sources.insert(canonical.clone(), manifest_key.clone());
        let resolved = match resolve_dependency_for_install(
            &root,
            &canonical,
            &spec,
            &old_lock,
            registry_flag.as_deref(),
            offline,
            &mut seen,
        ) {
            Ok(resolved) => resolved,
            Err(error) => return fail("install", error),
        };
        let canonical = resolved.manifest.package.name.clone();
        let stem = cache_stem(&canonical);
        let path = cache.join(format!("{stem}.mpk"));
        if let Err(error) = std::fs::write(&path, &resolved.bytes) {
            return fail("install", format!("cannot cache `{canonical}`: {error}"));
        }
        let reader = match PackageReader::open(&path) {
            Ok(reader) => reader,
            Err(error) => return fail("install", error),
        };
        if let Err(error) = reader.validate() {
            return fail("install", error);
        }
        // Shared cache: avoid duplicating the same package across projects.
        let global = cache_root().join("packages");
        if std::fs::create_dir_all(&global).is_ok() {
            let global_path = global.join(format!("{stem}-{}.mpk", resolved.version));
            if !global_path.exists() {
                let _ = std::fs::write(&global_path, &resolved.bytes);
            }
        }
        lock.entries.insert(
            canonical.clone(),
            DependencyLock {
                version: resolved.version.clone(),
                sha256: resolved.sha256.clone(),
                source: resolved.source.clone(),
                commit: resolved.commit.clone(),
            },
        );
        if dev {
            lock.dev.insert(canonical.clone());
        }
        println!("cached `{canonical}` {}", resolved.version);
    }
    if let Err(error) = write_lockfile(&root, &lock) {
        return fail("install", error);
    }
    println!("wrote morrow.lock");
    ExitCode::SUCCESS
}

pub fn command_add(arguments: &[String]) -> ExitCode {
    let mut dev = false;
    let mut path = None;
    let mut git = None;
    let mut rev = None;
    let mut tag = None;
    let mut branch = None;
    let mut registry = None;
    let mut version = None;
    let mut name = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--dev" => dev = true,
            "--path" => match option_value(arguments, &mut index, "--path") {
                Ok(value) => path = Some(value),
                Err(error) => return usage("add", error),
            },
            "--git" => match option_value(arguments, &mut index, "--git") {
                Ok(value) => git = Some(value),
                Err(error) => return usage("add", error),
            },
            "--rev" => match option_value(arguments, &mut index, "--rev") {
                Ok(value) => rev = Some(value),
                Err(error) => return usage("add", error),
            },
            "--tag" => match option_value(arguments, &mut index, "--tag") {
                Ok(value) => tag = Some(value),
                Err(error) => return usage("add", error),
            },
            "--branch" => match option_value(arguments, &mut index, "--branch") {
                Ok(value) => branch = Some(value),
                Err(error) => return usage("add", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("add", error),
            },
            "--version" => match option_value(arguments, &mut index, "--version") {
                Ok(value) => version = Some(value),
                Err(error) => return usage("add", error),
            },
            other if other.starts_with('-') => {
                return usage("add", format!("unknown option `{other}`"))
            }
            value => {
                if name.is_some() {
                    return usage("add", "pass one package name");
                }
                name = Some(value.to_string());
            }
        }
        index += 1;
    }
    if [&path, &git].iter().filter(|value| value.is_some()).count() > 1 {
        return usage("add", "choose one of --path and --git");
    }
    if [&rev, &tag, &branch]
        .iter()
        .filter(|value| value.is_some())
        .count()
        > 1
    {
        return usage("add", "choose at most one of --rev, --tag and --branch");
    }
    if git.is_none() && (rev.is_some() || tag.is_some() || branch.is_some()) {
        return usage(
            "add",
            "--rev, --tag and --branch apply to --git dependencies",
        );
    }
    let root = match project_root(None) {
        Ok(root) => root,
        Err(error) => return usage("add", error),
    };
    let mut manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("add", error),
    };
    let (dependency_name, spec) = if let Some(path) = path {
        let directory = PathBuf::from(&path);
        let dependency_manifest = if directory.is_dir() {
            match load_manifest(&directory) {
                Ok(manifest) => manifest,
                Err(error) => return fail("add", error),
            }
        } else {
            match PackageReader::open(&directory) {
                Ok(reader) => reader.manifest().clone(),
                Err(error) => return fail("add", error),
            }
        };
        (
            dependency_manifest.package.name.clone(),
            DependencySpec {
                path: Some(directory),
                ..DependencySpec::default()
            },
        )
    } else if let Some(url) = git {
        let derived = name.clone().unwrap_or_else(|| {
            url.trim_end_matches('/')
                .trim_end_matches(".git")
                .rsplit('/')
                .next()
                .unwrap_or("dependency")
                .to_string()
        });
        (
            derived,
            DependencySpec {
                git: Some(url),
                rev,
                tag,
                branch,
                representation: DependencyRepresentation::Nested,
                ..DependencySpec::default()
            },
        )
    } else {
        let Some(requested) = name else {
            return usage("add", "need a package name, --path DIR or --git URL");
        };
        let registry_ref = match resolve_registry(registry.as_deref(), None) {
            Some(registry) => registry,
            None => {
                return fail(
                    "add",
                    "no registry configured; use `--path DIR`, `--git URL`, `--registry URL|DIR`, set MORROW_REGISTRY, or run `morrow login`",
                )
            }
        };
        let (canonical, resolved_version) = match &registry_ref {
            RegistryRef::Url(url) => {
                let remote = RemoteRegistry::new(url, token_for(url, None));
                let (id, detail) = match resolve_remote_request(&remote, &requested) {
                    Ok(value) => value,
                    Err(error) => return fail("add", error),
                };
                let canonical = id.canonical();
                let version =
                    match pick_remote_version(&detail, &canonical, version.as_deref(), None) {
                        Ok(version) => version,
                        Err(error) => return fail("add", error),
                    };
                (canonical, version)
            }
            RegistryRef::Dir(dir) => {
                let resolved =
                    match crate::registry::find_dir_package(dir, &requested, version.as_deref()) {
                        Ok(resolved) => resolved,
                        Err(error) => return fail("add", error),
                    };
                (
                    resolved.manifest.package.name.clone(),
                    resolved.version.clone(),
                )
            }
        };
        let stored_version = match version {
            Some(version) => version,
            None => format!("^{resolved_version}"),
        };
        // Do not silently replace an existing legacy dependency with an
        // official package that later appeared under the same short name.
        if canonical != requested
            && !requested.starts_with('@')
            && (manifest.dependencies.contains_key(&requested)
                || manifest.dev_dependencies.contains_key(&requested))
        {
            return fail(
                "add",
                format!(
                    "`{requested}` is already a dependency under its legacy unqualified identity; use a fully qualified name or remove it first"
                ),
            );
        }
        (
            canonical,
            DependencySpec {
                version: Some(stored_version),
                registry: Some(match &registry_ref {
                    RegistryRef::Url(url) => url.clone(),
                    RegistryRef::Dir(dir) => dir.to_string_lossy().to_string(),
                }),
                ..DependencySpec::default()
            },
        )
    };
    if let Err(error) = manifest.set_dependency(&dependency_name, spec, dev) {
        return fail("add", error);
    }
    if let Err(error) = std::fs::write(
        manifest_path(&root),
        manifest.to_toml_string().unwrap_or_default(),
    ) {
        return fail("add", format!("cannot write manifest: {error}"));
    }
    println!(
        "added {}`{}`",
        if dev {
            "development dependency "
        } else {
            "dependency "
        },
        dependency_name
    );
    ExitCode::SUCCESS
}

pub fn command_remove(arguments: &[String]) -> ExitCode {
    let mut dev = false;
    let mut name = None;
    for argument in arguments {
        match argument.as_str() {
            "--dev" => dev = true,
            other if other.starts_with('-') => {
                return usage("remove", format!("unknown option `{other}`"))
            }
            value => {
                if name.is_some() {
                    return usage("remove", "pass one package name");
                }
                name = Some(value.to_string());
            }
        }
    }
    let Some(name) = name else {
        return usage("remove", "need a package name");
    };
    let root = match project_root(None) {
        Ok(root) => root,
        Err(error) => return usage("remove", error),
    };
    let mut manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("remove", error),
    };
    let key = match resolve_manifest_dependency_key(&manifest, &name) {
        Ok(key) => key,
        Err(error) => return fail("remove", error),
    };
    let removed =
        manifest.remove_dependency(&key, dev) || (!dev && manifest.remove_dependency(&key, true));
    if !removed {
        return fail("remove", format!("`{name}` is not a dependency"));
    }
    if let Err(error) = std::fs::write(
        manifest_path(&root),
        manifest.to_toml_string().unwrap_or_default(),
    ) {
        return fail("remove", format!("cannot write manifest: {error}"));
    }
    // Update an existing lockfile so the removed dependency (under either the
    // manifest key or its canonical lock identity) is no longer pinned.
    let lock_path = root.join("morrow.lock");
    if lock_path.is_file() {
        match read_lockfile(&lock_path) {
            Ok(mut lock) => {
                let before = lock.entries.len();
                lock.entries.remove(&key);
                lock.dev.remove(&key);
                if !key.starts_with('@') {
                    if let Ok(id) = PackageId::unqualified(&key) {
                        if let Ok(candidates) = PackageId::official_candidates(id.name()) {
                            let present: Vec<String> = candidates
                                .iter()
                                .map(PackageId::canonical)
                                .filter(|candidate| lock.entries.contains_key(candidate))
                                .collect();
                            if present.len() == 1 {
                                lock.entries.remove(&present[0]);
                                lock.dev.remove(&present[0]);
                            }
                        }
                    }
                }
                if lock.entries.len() != before {
                    if let Err(error) = write_lockfile(&root, &lock) {
                        return fail("remove", error);
                    }
                }
            }
            Err(error) => return fail("remove", error),
        }
    }
    println!("removed dependency `{key}`");
    ExitCode::SUCCESS
}

pub fn command_update(arguments: &[String]) -> ExitCode {
    let mut registry = None;
    let mut filters: Vec<String> = Vec::new();
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("update", error),
            },
            other if other.starts_with('-') => {
                return usage("update", format!("unknown option `{other}`"))
            }
            value => {
                if let Err(error) = PackageId::parse(value) {
                    return usage("update", error.to_string());
                }
                filters.push(value.to_string());
            }
        }
        index += 1;
    }
    let root = match project_root(None) {
        Ok(root) => root,
        Err(error) => return usage("update", error),
    };
    let mut manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("update", error),
    };
    let existing_lock = match read_lockfile(&root.join("morrow.lock")) {
        Ok(lock) => lock,
        Err(error) => return fail("update", error),
    };
    let mut updates: Vec<(String, String, DependencySpec, bool, String)> = Vec::new();
    let mut canonical_for_key: BTreeMap<String, String> = BTreeMap::new();
    let mut filter_matches: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (dev, dependencies) in [
        (false, manifest.dependencies.clone()),
        (true, manifest.dev_dependencies.clone()),
    ] {
        for (name, spec) in dependencies {
            if spec.path.is_some() || spec.git.is_some() {
                canonical_for_key.insert(name.clone(), name.clone());
                for filter in &filters {
                    if filter == &name && PackageId::parse(filter).is_ok_and(|id| id.is_qualified())
                    {
                        filter_matches
                            .entry(filter.clone())
                            .or_default()
                            .insert(name.clone());
                    } else if filter == &name && !filter.starts_with('@') {
                        filter_matches
                            .entry(filter.clone())
                            .or_default()
                            .insert(name.clone());
                    }
                }
                continue;
            }
            let Some(registry_ref) =
                resolve_registry(registry.as_deref(), spec.registry.as_deref())
            else {
                continue;
            };
            // A dependency already locked under an unqualified legacy name
            // keeps that identity; an official package added later must not
            // silently take it over.
            let preserve_legacy =
                !name.starts_with('@') && existing_lock.entries.contains_key(&name);
            let (canonical, resolved_version) = match &registry_ref {
                RegistryRef::Dir(dir) => {
                    let resolved = if preserve_legacy {
                        crate::registry::find_dir_package_exact(dir, &name, None)
                    } else {
                        crate::registry::find_dir_package(dir, &name, None)
                    };
                    match resolved {
                        Ok(resolved) => (
                            resolved.manifest.package.name.clone(),
                            resolved.version.clone(),
                        ),
                        Err(error) => return fail("update", error),
                    }
                }
                RegistryRef::Url(url) => {
                    let remote = RemoteRegistry::new(url, token_for(url, None));
                    let (canonical, detail) = if preserve_legacy {
                        (
                            name.clone(),
                            match remote.package(&name) {
                                Ok(detail) => detail,
                                Err(error) => return fail("update", error),
                            },
                        )
                    } else {
                        let (id, detail) = match resolve_remote_request(&remote, &name) {
                            Ok(value) => value,
                            Err(error) => return fail("update", error),
                        };
                        (id.canonical(), detail)
                    };
                    match pick_remote_version(&detail, &canonical, None, None) {
                        Ok(version) => (canonical, version),
                        Err(error) => return fail("update", error),
                    }
                }
            };
            canonical_for_key.insert(name.clone(), canonical.clone());
            let mut matched = filters.is_empty();
            for filter in &filters {
                let hit = if filter.starts_with('@') {
                    filter == &name || filter == &canonical
                } else {
                    filter == &name
                        || filter == &canonical
                        || canonical == format!("@morrow/{filter}")
                        || canonical == format!("@morrowlang/{filter}")
                };
                if hit {
                    matched = true;
                    filter_matches
                        .entry(filter.clone())
                        .or_default()
                        .insert(canonical.clone());
                }
            }
            if !matched {
                continue;
            }
            let mut updated = spec.clone();
            updated.version = Some(format!("^{resolved_version}"));
            updated.registry = Some(match &registry_ref {
                RegistryRef::Url(url) => url.clone(),
                RegistryRef::Dir(dir) => dir.to_string_lossy().to_string(),
            });
            println!("updated `{canonical}` to {resolved_version}");
            updates.push((name, canonical, updated, dev, resolved_version));
        }
    }
    if !filters.is_empty() {
        for filter in &filters {
            match filter_matches.get(filter) {
                None => return fail("update", format!("`{filter}` is not a dependency")),
                Some(matches) if matches.len() > 1 => {
                    return fail(
                        "update",
                        format!(
                            "`{filter}` is ambiguous: matches {}; pass a fully qualified name",
                            matches
                                .iter()
                                .map(|candidate| format!("`{candidate}`"))
                                .collect::<Vec<_>>()
                                .join(" and ")
                        ),
                    )
                }
                Some(_) => {}
            }
        }
    }
    if updates.is_empty() {
        println!("no registry dependencies to update");
        return ExitCode::SUCCESS;
    }
    let mut seen_updated: BTreeMap<String, String> = BTreeMap::new();
    for (old_name, canonical, _, _, _) in &updates {
        if let Some(previous) = seen_updated.insert(canonical.clone(), old_name.clone()) {
            return fail(
                "update",
                format!(
                    "dependencies `{previous}` and `{old_name}` both resolve to `{canonical}`; keep one spelling"
                ),
            );
        }
    }
    for (old_name, canonical, updated, dev, _) in updates {
        canonical_for_key.insert(old_name.clone(), canonical.clone());
        canonical_for_key.insert(canonical.clone(), canonical.clone());
        if old_name != canonical {
            manifest.remove_dependency(&old_name, dev);
        }
        if let Err(error) = manifest.set_dependency(&canonical, updated, dev) {
            return fail("update", error);
        }
    }
    if let Err(error) = std::fs::write(
        manifest_path(&root),
        manifest.to_toml_string().unwrap_or_default(),
    ) {
        return fail("update", format!("cannot write manifest: {error}"));
    }
    // Drop registry pins that no longer satisfy the new requirements, and move
    // respecified dependencies to their canonical lock identities.
    let mut old = match read_lockfile(&root.join("morrow.lock")) {
        Ok(lock) => lock,
        Err(error) => return fail("update", error),
    };
    let before = old.entries.len();
    old.entries.retain(|entry_name, entry| {
        let mut specs = Vec::new();
        for (key, spec) in manifest
            .dependencies
            .iter()
            .chain(manifest.dev_dependencies.iter())
        {
            let mapped = canonical_for_key
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.clone());
            if key == entry_name || mapped == entry_name.as_str() {
                specs.push(spec);
            }
        }
        specs.into_iter().any(|spec| {
            if spec.path.is_some() || spec.git.is_some() {
                true
            } else {
                spec.version
                    .as_deref()
                    .map(|requirement| {
                        VersionReq::parse(requirement)
                            .map(|req| req.matches_str(&entry.version))
                            .unwrap_or(false)
                    })
                    .unwrap_or(true)
            }
        })
    });
    if old.entries.len() != before || manifest.dependencies.is_empty() {
        if let Err(error) = write_lockfile(&root, &old) {
            return fail("update", error);
        }
    }
    let installed = command_install(&[]);
    if installed != ExitCode::SUCCESS {
        return installed;
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// package / publish / search / info / download / tree
// ---------------------------------------------------------------------------

pub fn command_package_publish(arguments: &[String], command_name: &str) -> ExitCode {
    let mut root = None;
    let mut dry_run = false;
    let mut registry = None;
    let mut sign_key = None;
    let mut token = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--dry-run" => dry_run = true,
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage(command_name, error),
            },
            "--sign" | "--key" => match option_value(arguments, &mut index, "--sign") {
                Ok(value) => sign_key = Some(value),
                Err(error) => return usage(command_name, error),
            },
            "--token" => match option_value(arguments, &mut index, "--token") {
                Ok(value) => token = Some(value),
                Err(error) => return usage(command_name, error),
            },
            other if other.starts_with('-') => {
                return usage(command_name, format!("unknown option `{other}`"))
            }
            value => {
                if root.is_some() {
                    return usage(command_name, "pass one project directory");
                }
                root = Some(value.to_string());
            }
        }
        index += 1;
    }
    let root = match project_root(root.as_deref()) {
        Ok(root) => root,
        Err(error) => return usage(command_name, error),
    };
    let temp = root.join(".morrow/publish.mpk");
    if let Some(parent) = temp.parent() {
        if let Err(error) = std::fs::create_dir_all(parent) {
            return fail(
                command_name,
                format!("cannot create build directory: {error}"),
            );
        }
    }
    let (built, _report) =
        match build_project_package(&root, Some(&temp), false, 0, &mut BTreeSet::new()) {
            Ok(value) => value,
            Err(error) => return fail(command_name, error),
        };
    let manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail(command_name, error),
    };
    let bytes = match std::fs::read(&built) {
        Ok(bytes) => bytes,
        Err(error) => return fail(command_name, format!("cannot read built package: {error}")),
    };
    let sha256_hex = archive_sha256(&bytes);
    println!(
        "validated `{}` {}: {} bytes, sha256 {}",
        manifest.package.name,
        manifest.package.version,
        bytes.len(),
        sha256_hex
    );
    let mut signature: Option<PackageSignature> = None;
    if let Some(key_path) = &sign_key {
        let text = match std::fs::read_to_string(key_path) {
            Ok(text) => text,
            Err(error) => {
                let _ = std::fs::remove_file(&built);
                return fail(
                    command_name,
                    format!("cannot read key `{key_path}`: {error}"),
                );
            }
        };
        let seed = match decode_key_file(&text) {
            Ok(seed) => seed,
            Err(error) => {
                let _ = std::fs::remove_file(&built);
                return fail(command_name, error);
            }
        };
        match sign_package_hash(
            &seed,
            &manifest.package.name,
            &manifest.package.version,
            &sha256_hex,
            None,
        ) {
            Ok(record) => {
                println!("signed with key {}", record.public_key);
                signature = Some(record);
            }
            Err(error) => {
                let _ = std::fs::remove_file(&built);
                return fail(command_name, error);
            }
        }
    }
    if dry_run {
        let _ = std::fs::remove_file(&built);
        println!("dry run: nothing was published");
        return ExitCode::SUCCESS;
    }
    let registry = match resolve_registry(registry.as_deref(), None) {
        Some(registry) => registry,
        None => {
            let _ = std::fs::remove_file(&built);
            return fail(
                command_name,
                "no registry configured; pass --registry URL|DIR, set MORROW_REGISTRY, or log in with `morrow pkg login --registry URL --token TOKEN`",
            );
        }
    };
    let result: Result<String, String> = match &registry {
        RegistryRef::Dir(path) => (|| {
            std::fs::create_dir_all(path)
                .map_err(|error| format!("cannot create registry: {error}"))?;
            let destination = path.join(format!(
                "{}-{}.mpk",
                cache_stem(&manifest.package.name),
                manifest.package.version
            ));
            if destination.exists() {
                return Err(format!(
                    "`{}` already exists; published versions are immutable",
                    destination.display()
                ));
            }
            std::fs::copy(&built, &destination)
                .map_err(|error| format!("cannot publish: {error}"))?;
            if let Some(signature) = &signature {
                let text = signature
                    .to_json_pretty()
                    .map_err(|error| error.to_string())?;
                let signature_path = destination.with_extension("mpk.sig.json");
                std::fs::write(&signature_path, text)
                    .map_err(|error| format!("cannot write signature: {error}"))?;
            }
            Ok(format!("published to `{}`", destination.display()))
        })(),
        RegistryRef::Url(url) => {
            let token = token_for(url, token.as_deref());
            match token {
                None => Err(format!(
                    "publishing to `{url}` needs an API token; run `morrow pkg login --registry {url} --token TOKEN` or set MORROW_TOKEN"
                )),
                Some(token) => {
                    let remote = RemoteRegistry::new(url, Some(token));
                    match remote.publish(&bytes, signature.as_ref()) {
                        Ok(value) => Ok(format!(
                            "published `{}` {} to {url} (sha256 {})",
                            manifest.package.name,
                            manifest.package.version,
                            value
                                .get("sha256")
                                .and_then(|field| field.as_str())
                                .unwrap_or(&sha256_hex)
                        )),
                        Err(error) => Err(error),
                    }
                }
            }
        }
    };
    let _ = std::fs::remove_file(&built);
    match result {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => fail(command_name, error),
    }
}

pub fn command_search(arguments: &[String]) -> ExitCode {
    let mut query = String::new();
    let mut registry = None;
    let mut kind = None;
    let mut category = None;
    let mut owner = None;
    let mut limit = None;
    let mut json = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--json" => json = true,
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("search", error),
            },
            "--kind" => match option_value(arguments, &mut index, "--kind") {
                Ok(value) => kind = Some(value),
                Err(error) => return usage("search", error),
            },
            "--category" => match option_value(arguments, &mut index, "--category") {
                Ok(value) => category = Some(value),
                Err(error) => return usage("search", error),
            },
            "--owner" => match option_value(arguments, &mut index, "--owner") {
                Ok(value) => owner = Some(value),
                Err(error) => return usage("search", error),
            },
            "--limit" => match option_value(arguments, &mut index, "--limit") {
                Ok(value) => match value.parse() {
                    Ok(parsed) => limit = Some(parsed),
                    Err(_) => return usage("search", "--limit needs a number"),
                },
                Err(error) => return usage("search", error),
            },
            other if other.starts_with('-') => {
                return usage("search", format!("unknown option `{other}`"))
            }
            value => {
                if !query.is_empty() {
                    query.push(' ');
                }
                query.push_str(value);
            }
        }
        index += 1;
    }
    let registry = match resolve_registry(registry.as_deref(), None) {
        Some(registry) => registry,
        None => RegistryRef::Dir(PathBuf::from(".")),
    };
    match registry {
        RegistryRef::Url(url) => {
            let remote = RemoteRegistry::new(&url, token_for(&url, None));
            let value = match remote.search(
                &query,
                kind.as_deref(),
                category.as_deref(),
                owner.as_deref(),
                limit,
            ) {
                Ok(value) => value,
                Err(error) => return fail("search", error),
            };
            if json {
                match serde_json::to_string_pretty(&value) {
                    Ok(text) => println!("{text}"),
                    Err(error) => return fail("search", error),
                }
                return ExitCode::SUCCESS;
            }
            if let Some(packages) = value.get("packages").and_then(|value| value.as_array()) {
                for package in packages {
                    println!(
                        "{} {}\t{}",
                        package.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        package
                            .get("latest_version")
                            .and_then(|v| v.as_str())
                            .unwrap_or("-"),
                        package
                            .get("description")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                    );
                }
            }
            ExitCode::SUCCESS
        }
        RegistryRef::Dir(directory) => {
            let Ok(entries) = std::fs::read_dir(&directory) else {
                return fail(
                    "search",
                    format!("cannot read registry `{}`", directory.display()),
                );
            };
            let mut found: BTreeMap<
                String,
                (
                    Version,
                    String,
                    String,
                    ProjectType,
                    Vec<String>,
                    Vec<String>,
                ),
            > = BTreeMap::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
                    continue;
                }
                let Ok(reader) = PackageReader::open(&path) else {
                    continue;
                };
                let info = reader.package_info().clone();
                let Ok(version) = Version::parse(&info.version) else {
                    continue;
                };
                let replace = match found.get(&info.name) {
                    Some((existing, ..)) => version > *existing,
                    None => true,
                };
                if replace {
                    found.insert(
                        info.name.clone(),
                        (
                            version,
                            info.version.clone(),
                            info.description.unwrap_or_default(),
                            info.kind,
                            info.keywords,
                            info.categories,
                        ),
                    );
                }
            }
            let needle = query.to_lowercase();
            let mut rows: Vec<(String, String, String, String, String, Vec<String>)> = Vec::new();
            for (name, (_, version, description, package_kind, keywords, categories)) in found {
                if let Some(kind_filter) = &kind {
                    if package_kind.as_str() != kind_filter.to_lowercase() {
                        continue;
                    }
                }
                if let Some(category_filter) = &category {
                    if !categories
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(category_filter))
                    {
                        continue;
                    }
                }
                let haystack =
                    format!("{name} {description} {}", keywords.join(" ")).to_lowercase();
                if needle.is_empty() || haystack.contains(&needle) {
                    rows.push((
                        name,
                        version.clone(),
                        description.clone(),
                        package_kind.as_str().to_string(),
                        version,
                        categories,
                    ));
                }
            }
            rows.sort_by(|left, right| left.0.cmp(&right.0));
            if let Some(limit) = limit {
                rows.truncate(limit);
            }
            if json {
                let packages: Vec<serde_json::Value> = rows
                    .iter()
                    .map(
                        |(name, version, description, package_kind, _, categories)| {
                            serde_json::json!({
                                "name": name,
                                "latest_version": version,
                                "description": description,
                                "kind": package_kind,
                                "categories": categories,
                            })
                        },
                    )
                    .collect();
                let value = serde_json::json!({ "packages": packages, "total": rows.len() });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
            } else {
                for (name, version, description, ..) in rows {
                    println!("{name} {version}\t{description}");
                }
            }
            ExitCode::SUCCESS
        }
    }
}

pub fn command_info(arguments: &[String]) -> ExitCode {
    let mut target = None;
    let mut json = false;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--json" => json = true,
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg info", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg info", format!("unknown option `{other}`"))
            }
            value => {
                if target.is_some() {
                    return usage("pkg info", "pass one package name");
                }
                target = Some(value.to_string());
            }
        }
        index += 1;
    }
    let Some(target) = target else {
        return usage("pkg info", "need a package name or NAME@VERSION");
    };
    let (name, version) = match parse_name_version(&target) {
        Ok(value) => value,
        Err(error) => return usage("pkg info", error),
    };
    let registry = match resolve_registry(registry.as_deref(), None) {
        Some(registry) => registry,
        None => RegistryRef::Dir(PathBuf::from(".")),
    };
    match registry {
        RegistryRef::Url(url) => {
            let remote = RemoteRegistry::new(&url, token_for(&url, None));
            let (id, _) = match resolve_remote_request(&remote, &name) {
                Ok(value) => value,
                Err(error) => return fail("pkg info", error),
            };
            let name = id.canonical();
            let value = match &version {
                Some(version) => remote
                    .version(&name, version)
                    .or_else(|_| remote.package(&name)),
                None => remote.package(&name),
            };
            let value = match value {
                Ok(value) => value,
                Err(error) => return fail("pkg info", error),
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
                return ExitCode::SUCCESS;
            }
            print_human_info(&value);
            ExitCode::SUCCESS
        }
        RegistryRef::Dir(directory) => {
            let directory = directory;
            let discovered = match crate::registry::find_dir_package(&directory, &name, None) {
                Ok(resolved) => resolved,
                Err(error) => return fail("pkg info", error),
            };
            let name = discovered.manifest.package.name.clone();
            let bytes = if let Some(version) = &version {
                let mut found = None;
                if let Ok(entries) = std::fs::read_dir(&directory) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
                            continue;
                        }
                        if let Ok(reader) = PackageReader::open(&path) {
                            if reader.package_info().name == name
                                && &reader.package_info().version == version
                            {
                                found = std::fs::read(&path).ok();
                                break;
                            }
                        }
                    }
                }
                match found {
                    Some(bytes) => bytes,
                    None => {
                        return fail(
                            "pkg info",
                            format!(
                                "`{name}` has no version `{version}` in `{}`",
                                directory.display()
                            ),
                        )
                    }
                }
            } else {
                discovered.bytes.clone()
            };
            let reader = match PackageReader::from_bytes(bytes.clone()) {
                Ok(reader) => reader,
                Err(error) => return fail("pkg info", error),
            };
            let info = reader.package_info();
            let sha256_hex = archive_sha256(&bytes);
            let mut versions = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&directory) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
                        continue;
                    }
                    if let Ok(other) = PackageReader::open(&path) {
                        if other.package_info().name == name {
                            versions.push(other.package_info().version.clone());
                        }
                    }
                }
            }
            versions.sort_by_key(|value| Version::parse(value).ok());
            if json {
                let value = serde_json::json!({
                    "name": info.name,
                    "version": info.version,
                    "kind": info.kind,
                    "description": info.description,
                    "license": info.license,
                    "sha256": sha256_hex,
                    "size": bytes.len(),
                    "dependencies": reader.manifest().dependencies,
                    "versions": versions,
                    "signed": directory.join(format!("{}-{}.mpk.sig.json", cache_stem(&info.name), info.version)).is_file(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
                return ExitCode::SUCCESS;
            }
            println!("name: {}", info.name);
            println!("version: {}", info.version);
            println!("kind: {}", info.kind);
            if let Some(description) = &info.description {
                println!("description: {description}");
            }
            if let Some(license) = &info.license {
                println!("license: {license}");
            }
            println!("sha256: {sha256_hex}");
            println!("size: {}", bytes.len());
            println!("versions: {}", versions.join(", "));
            if !reader.manifest().dependencies.is_empty() {
                println!("dependencies:");
                for (dependency, spec) in &reader.manifest().dependencies {
                    println!(
                        "  {dependency} {}",
                        spec.version.clone().unwrap_or_else(|| spec
                            .path
                            .as_ref()
                            .map(|path| path.display().to_string())
                            .or_else(|| spec.git.clone())
                            .unwrap_or_default())
                    );
                }
            }
            ExitCode::SUCCESS
        }
    }
}

fn print_human_info(value: &serde_json::Value) {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(|field| field.as_str())
            .unwrap_or("-")
    };
    println!("name: {}", text("name"));
    if let Some(version) = value.get("version").and_then(|field| field.as_str()) {
        println!("version: {version}");
        println!("sha256: {}", text("sha256"));
        println!(
            "yanked: {}",
            value
                .get("yanked")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        );
        if let Some(reason) = value.get("yank_reason").and_then(|field| field.as_str()) {
            println!("yank reason: {reason}");
        }
    } else {
        println!("latest: {}", text("latest_version"));
        println!("kind: {}", text("kind"));
        if let Some(description) = value.get("description").and_then(|field| field.as_str()) {
            println!("description: {description}");
        }
        if let Some(license) = value.get("license").and_then(|field| field.as_str()) {
            println!("license: {license}");
        }
        if let Some(owners) = value.get("owners").and_then(|field| field.as_array()) {
            let owners: Vec<&str> = owners.iter().filter_map(|v| v.as_str()).collect();
            println!("owners: {}", owners.join(", "));
        }
        println!(
            "downloads: {}",
            value
                .get("downloads")
                .and_then(|field| field.as_u64())
                .unwrap_or(0)
        );
        if let Some(versions) = value.get("all_versions").and_then(|field| field.as_array()) {
            println!("versions:");
            for entry in versions {
                let version = entry.get("version").and_then(|v| v.as_str()).unwrap_or("-");
                let yanked = entry
                    .get("yanked")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let signed = entry
                    .get("signature")
                    .map(|v| !v.is_null())
                    .unwrap_or(false);
                println!(
                    "  {version}  sha256={}  {}{}{}",
                    entry.get("sha256").and_then(|v| v.as_str()).unwrap_or("-"),
                    if signed { "signed" } else { "unsigned" },
                    if yanked { "  yanked" } else { "" },
                    entry
                        .get("yank_reason")
                        .and_then(|v| v.as_str())
                        .map(|reason| format!(" ({reason})"))
                        .unwrap_or_default()
                );
                if let Some(dependencies) = entry.get("dependencies").and_then(|v| v.as_object()) {
                    for (name, spec) in dependencies {
                        println!(
                            "    dependency {name} {}",
                            spec.get("version").and_then(|v| v.as_str()).unwrap_or("*")
                        );
                    }
                }
            }
        }
    }
}

pub fn command_download(arguments: &[String]) -> ExitCode {
    let mut target = None;
    let mut output = None;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-o" | "--out" => match option_value(arguments, &mut index, "--out") {
                Ok(value) => output = Some(PathBuf::from(value)),
                Err(error) => return usage("pkg download", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg download", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg download", format!("unknown option `{other}`"))
            }
            value => {
                if target.is_some() {
                    return usage("pkg download", "pass one package name");
                }
                target = Some(value.to_string());
            }
        }
        index += 1;
    }
    let Some(target) = target else {
        return usage("pkg download", "need NAME or NAME@VERSION");
    };
    let (name, version) = match parse_name_version(&target) {
        Ok(value) => value,
        Err(error) => return usage("pkg download", error),
    };
    let registry = match resolve_registry(registry.as_deref(), None) {
        Some(registry) => registry,
        None => RegistryRef::Dir(PathBuf::from(".")),
    };
    let root = project_root(None).unwrap_or_else(|_| PathBuf::from("."));
    let (bytes, _manifest, resolved_version, signature) =
        match fetch_package_bytes(&registry, &root, &name, version.as_deref()) {
            Ok(value) => value,
            Err(error) => return fail("pkg download", error),
        };
    let output = output.unwrap_or_else(|| {
        PathBuf::from(format!(
            "{}-{}.mpk",
            cache_stem(&_manifest.package.name),
            resolved_version
        ))
    });
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                return fail(
                    "pkg download",
                    format!("cannot create `{}`: {error}", parent.display()),
                );
            }
        }
    }
    if let Err(error) = std::fs::write(&output, &bytes) {
        return fail(
            "pkg download",
            format!("cannot write `{}`: {error}", output.display()),
        );
    }
    if let Some(signature) = &signature {
        let signature_path = PathBuf::from(format!("{}.sig.json", output.display()));
        match signature.to_json_pretty() {
            Ok(text) => {
                if let Err(error) = std::fs::write(&signature_path, text) {
                    return fail("pkg download", format!("cannot write signature: {error}"));
                }
            }
            Err(error) => return fail("pkg download", error),
        }
    }
    println!(
        "downloaded `{}` {resolved_version} to `{}` (sha256 {}){}",
        _manifest.package.name,
        output.display(),
        archive_sha256(&bytes),
        signature
            .as_ref()
            .map(|signature| format!(", signed by {}", signature.public_key))
            .unwrap_or_default()
    );
    ExitCode::SUCCESS
}

#[derive(Clone)]
struct TreeNode {
    name: String,
    version: String,
    source: String,
    dev: bool,
    dependencies: Vec<TreeNode>,
}

fn cached_package(root: &Path, name: &str, version: &str) -> Option<PackageReader> {
    let stem = cache_stem(name);
    let project = root.join(".morrow/packages").join(format!("{stem}.mpk"));
    if let Ok(reader) = PackageReader::open(&project) {
        return Some(reader);
    }
    let global = cache_root()
        .join("packages")
        .join(format!("{stem}-{version}.mpk"));
    PackageReader::open(&global).ok()
}

/// Find the lock key for a manifest dependency spelling. Canonical lock keys win;
/// legacy unqualified manifest keys also match a unique official namespace entry.
fn lock_key_for_dependency(lock: &LockFile, name: &str) -> Option<String> {
    if lock.entries.contains_key(name) {
        return Some(name.to_string());
    }
    let id = PackageId::parse(name).ok()?;
    if id.is_qualified() {
        return None;
    }
    let candidates = PackageId::official_candidates(id.name()).ok()?;
    let present: Vec<String> = candidates
        .iter()
        .map(PackageId::canonical)
        .filter(|candidate| lock.entries.contains_key(candidate))
        .collect();
    if present.len() == 1 {
        Some(present[0].clone())
    } else {
        None
    }
}

fn build_tree(
    root: &Path,
    name: &str,
    lock: &LockFile,
    seen: &mut Vec<String>,
    fallback_version: &str,
    fallback_source: &str,
) -> TreeNode {
    let lock_name = lock_key_for_dependency(lock, name).unwrap_or_else(|| name.to_string());
    let entry = lock.entries.get(&lock_name);
    let version = entry
        .map(|entry| entry.version.clone())
        .unwrap_or_else(|| fallback_version.to_string());
    let source = entry
        .map(|entry| entry.source.clone())
        .unwrap_or_else(|| fallback_source.to_string());
    let mut node = TreeNode {
        name: lock_name.clone(),
        version,
        source,
        dev: lock.dev.contains(&lock_name),
        dependencies: Vec::new(),
    };
    if seen.iter().any(|visited| visited == &lock_name) || seen.len() > 32 {
        return node;
    }
    seen.push(lock_name.clone());
    if let Some(reader) = cached_package(root, &lock_name, &node.version) {
        for (child, spec) in &reader.manifest().dependencies {
            let child_name = lock_key_for_dependency(lock, child).unwrap_or_else(|| child.clone());
            let child_entry = lock.entries.get(&child_name);
            let child_version = child_entry
                .map(|entry| entry.version.clone())
                .unwrap_or_else(|| spec.version.clone().unwrap_or_else(|| "*".into()));
            let child_source = child_entry
                .map(|entry| entry.source.clone())
                .unwrap_or_else(|| "unresolved".into());
            node.dependencies.push(build_tree(
                root,
                &child_name,
                lock,
                seen,
                &child_version,
                &child_source,
            ));
        }
    }
    seen.pop();
    node
}

fn print_tree(node: &TreeNode, prefix: &str, last: bool, is_root: bool) {
    let label = format!(
        "{} {} ({}{})",
        node.name,
        node.version,
        node.source,
        if node.dev { ", dev" } else { "" }
    );
    if is_root {
        println!("{label}");
    } else {
        println!("{prefix}{}{label}", if last { "└── " } else { "├── " });
    }
    let child_prefix = if is_root {
        String::new()
    } else {
        format!("{prefix}{}", if last { "    " } else { "│   " })
    };
    let count = node.dependencies.len();
    for (index, child) in node.dependencies.iter().enumerate() {
        print_tree(child, &child_prefix, index + 1 == count, false);
    }
}

fn tree_json(node: &TreeNode) -> serde_json::Value {
    serde_json::json!({
        "name": node.name,
        "version": node.version,
        "source": node.source,
        "dev": node.dev,
        "dependencies": node.dependencies.iter().map(tree_json).collect::<Vec<_>>(),
    })
}

pub fn command_tree(arguments: &[String]) -> ExitCode {
    let mut json = false;
    for argument in arguments {
        match argument.as_str() {
            "--json" => json = true,
            other => return usage("pkg tree", format!("unknown option `{other}`")),
        }
    }
    let root = match project_root(None) {
        Ok(root) => root,
        Err(error) => return usage("pkg tree", error),
    };
    let manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("pkg tree", error),
    };
    let lock = match read_lockfile(&root.join("morrow.lock")) {
        Ok(lock) => lock,
        Err(error) => return fail("pkg tree", error),
    };
    if lock.entries.is_empty() {
        return fail(
            "pkg tree",
            "no locked dependencies; run `morrow install` first",
        );
    }
    let mut tree = TreeNode {
        name: manifest.package.name.clone(),
        version: manifest.package.version.clone(),
        source: "project".into(),
        dev: false,
        dependencies: Vec::new(),
    };
    let mut seen = Vec::new();
    for (name, spec) in &manifest.dependencies {
        let lock_key = lock_key_for_dependency(&lock, name).unwrap_or_else(|| name.clone());
        let version = lock
            .entries
            .get(&lock_key)
            .map(|e| e.version.clone())
            .unwrap_or_else(|| spec.version.clone().unwrap_or_else(|| "*".into()));
        tree.dependencies.push(build_tree(
            &root,
            &lock_key,
            &lock,
            &mut seen,
            &version,
            "unresolved",
        ));
    }
    for (name, spec) in &manifest.dev_dependencies {
        if manifest.dependencies.contains_key(name) {
            continue;
        }
        let lock_key = lock_key_for_dependency(&lock, name).unwrap_or_else(|| name.clone());
        let version = lock
            .entries
            .get(&lock_key)
            .map(|e| e.version.clone())
            .unwrap_or_else(|| spec.version.clone().unwrap_or_else(|| "*".into()));
        tree.dependencies.push(build_tree(
            &root,
            &lock_key,
            &lock,
            &mut seen,
            &version,
            "unresolved",
        ));
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&tree_json(&tree)).unwrap_or_default()
        );
    } else {
        print_tree(&tree, "", true, true);
    }
    ExitCode::SUCCESS
}

// ---------------------------------------------------------------------------
// Signatures, keys, yanking, owners, reports
// ---------------------------------------------------------------------------

pub fn command_keygen(arguments: &[String]) -> ExitCode {
    let mut output = PathBuf::from("morrow.key");
    let mut force = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-o" | "--out" => match option_value(arguments, &mut index, "--out") {
                Ok(value) => output = PathBuf::from(value),
                Err(error) => return usage("pkg keygen", error),
            },
            "--force" => force = true,
            other => return usage("pkg keygen", format!("unknown option `{other}`")),
        }
        index += 1;
    }
    if output.exists() && !force {
        return fail(
            "pkg keygen",
            format!(
                "`{}` already exists; pass --force to replace it",
                output.display()
            ),
        );
    }
    let seed = match generate_seed() {
        Ok(seed) => seed,
        Err(error) => return fail("pkg keygen", error),
    };
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            if let Err(error) = std::fs::create_dir_all(parent) {
                return fail(
                    "pkg keygen",
                    format!("cannot create `{}`: {error}", parent.display()),
                );
            }
        }
    }
    if let Err(error) = std::fs::write(&output, encode_key_file(&seed)) {
        return fail(
            "pkg keygen",
            format!("cannot write `{}`: {error}", output.display()),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&output, std::fs::Permissions::from_mode(0o600));
    }
    println!("private key: {} (keep it secret)", output.display());
    println!("public key:  {}", public_key_hex(&seed));
    ExitCode::SUCCESS
}

fn read_key(path: &str) -> Result<[u8; 32], String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read key `{path}`: {error}"))?;
    decode_key_file(&text).map_err(|error| error.to_string())
}

fn package_identity(bytes: &[u8]) -> Result<(String, String, String), String> {
    let reader = PackageReader::from_bytes(bytes.to_vec())
        .map_err(|error| format!("invalid package: {error}"))?;
    reader
        .validate()
        .map_err(|error| format!("package failed verification: {error}"))?;
    Ok((
        reader.package_info().name.clone(),
        reader.package_info().version.clone(),
        archive_sha256(bytes),
    ))
}

pub fn command_sign(arguments: &[String]) -> ExitCode {
    let mut file = None;
    let mut key = None;
    let mut output = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--key" | "-k" => match option_value(arguments, &mut index, "--key") {
                Ok(value) => key = Some(value),
                Err(error) => return usage("pkg sign", error),
            },
            "-o" | "--out" => match option_value(arguments, &mut index, "--out") {
                Ok(value) => output = Some(PathBuf::from(value)),
                Err(error) => return usage("pkg sign", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg sign", format!("unknown option `{other}`"))
            }
            value => {
                if file.is_some() {
                    return usage("pkg sign", "pass one package file");
                }
                file = Some(value.to_string());
            }
        }
        index += 1;
    }
    let (Some(file), Some(key)) = (file, key) else {
        return usage(
            "pkg sign",
            "use `morrow pkg sign FILE --key KEYFILE [--out FILE.sig.json]`",
        );
    };
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(error) => return fail("pkg sign", format!("cannot read `{file}`: {error}")),
    };
    let (name, version, sha256_hex) = match package_identity(&bytes) {
        Ok(value) => value,
        Err(error) => return fail("pkg sign", error),
    };
    let seed = match read_key(&key) {
        Ok(seed) => seed,
        Err(error) => return fail("pkg sign", error),
    };
    let signature = match sign_package_hash(&seed, &name, &version, &sha256_hex, None) {
        Ok(signature) => signature,
        Err(error) => return fail("pkg sign", error),
    };
    let output = output.unwrap_or_else(|| PathBuf::from(format!("{file}.sig.json")));
    let text = match signature.to_json_pretty() {
        Ok(text) => text,
        Err(error) => return fail("pkg sign", error),
    };
    if let Err(error) = std::fs::write(&output, text) {
        return fail(
            "pkg sign",
            format!("cannot write `{}`: {error}", output.display()),
        );
    }
    println!("signed `{name}` {version} (sha256 {sha256_hex})");
    println!("public key: {}", signature.public_key);
    println!("signature: {}", output.display());
    ExitCode::SUCCESS
}

pub fn verify_package_file(
    file: &str,
    signature_path: Option<&str>,
    public_key: Option<&str>,
) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("cannot read `{file}`: {error}"))?;
    let (name, version, sha256_hex) = package_identity(&bytes)?;
    let signature_path = signature_path.map(PathBuf::from).or_else(|| {
        let candidate = PathBuf::from(format!("{file}.sig.json"));
        candidate.is_file().then_some(candidate)
    });
    match signature_path {
        None => {
            if public_key.is_some() {
                return Err("--public-key needs a signature file".into());
            }
            Ok(format!(
                "package `{name}` {version} is valid (sha256 {sha256_hex}); no signature file found"
            ))
        }
        Some(path) => {
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("cannot read signature `{}`: {error}", path.display()))?;
            let signature =
                PackageSignature::from_json(&text).map_err(|error| error.to_string())?;
            if signature.package != name || signature.version != version {
                return Err(format!(
                    "signature is for `{}` {}, not `{name}` {version}",
                    signature.package, signature.version
                ));
            }
            if signature.sha256 != sha256_hex {
                return Err("signature does not match this package's sha256".into());
            }
            if let Some(expected) = public_key {
                if !expected.eq_ignore_ascii_case(&signature.public_key) {
                    return Err(format!(
                        "package is signed by {}, not by the expected public key",
                        signature.public_key
                    ));
                }
            }
            signature.verify().map_err(|error| error.to_string())?;
            Ok(format!(
                "verified `{name}` {version} (sha256 {sha256_hex}) signed by {}",
                signature.public_key
            ))
        }
    }
}

pub fn command_verify(arguments: &[String]) -> ExitCode {
    let mut file = None;
    let mut signature = None;
    let mut public_key = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--signature" => match option_value(arguments, &mut index, "--signature") {
                Ok(value) => signature = Some(value),
                Err(error) => return usage("pkg verify", error),
            },
            "--public-key" => match option_value(arguments, &mut index, "--public-key") {
                Ok(value) => public_key = Some(value),
                Err(error) => return usage("pkg verify", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg verify", format!("unknown option `{other}`"))
            }
            value => {
                if file.is_some() {
                    return usage("pkg verify", "pass one package file");
                }
                file = Some(value.to_string());
            }
        }
        index += 1;
    }
    let Some(file) = file else {
        return usage("pkg verify", "need a `.mpk` file");
    };
    match verify_package_file(&file, signature.as_deref(), public_key.as_deref()) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg verify", error),
    }
}

fn remote_for_url(
    url: Option<&str>,
    explicit_token: Option<&str>,
) -> Result<RemoteRegistry, String> {
    let registry = match url {
        Some(url) => RegistryRef::Url(normalize_registry_url(url)),
        None => match resolve_registry(None, None) {
            Some(RegistryRef::Url(url)) => RegistryRef::Url(url),
            Some(RegistryRef::Dir(_)) => {
                return Err("this command needs an HTTP(S) registry URL, not a directory".into())
            }
            None => {
                return Err(
                    "no registry configured; pass --registry URL or run `morrow pkg login --registry URL --token TOKEN`"
                        .into(),
                )
            }
        },
    };
    match registry {
        RegistryRef::Url(url) => {
            let token = if explicit_token.is_some() {
                explicit_token.map(str::to_string)
            } else {
                token_for(&url, None)
            };
            Ok(RemoteRegistry::new(&url, token))
        }
        RegistryRef::Dir(_) => unreachable!(),
    }
}

pub fn command_yank(arguments: &[String]) -> ExitCode {
    let mut target = None;
    let mut reason = None;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--reason" => match option_value(arguments, &mut index, "--reason") {
                Ok(value) => reason = Some(value),
                Err(error) => return usage("pkg yank", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg yank", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg yank", format!("unknown option `{other}`"))
            }
            value => {
                if target.is_some() {
                    return usage("pkg yank", "pass NAME@VERSION");
                }
                target = Some(value.to_string());
            }
        }
        index += 1;
    }
    let (Some(target), Some(reason)) = (target, reason) else {
        return usage(
            "pkg yank",
            "use `morrow pkg yank NAME@VERSION --reason TEXT`",
        );
    };
    let (name, version) = match parse_name_version(&target) {
        Ok((name, Some(version))) => (name, version),
        Ok((_, None)) => return usage("pkg yank", "give an exact version: NAME@VERSION"),
        Err(error) => return usage("pkg yank", error),
    };
    let remote = match remote_for_url(registry.as_deref(), None) {
        Ok(remote) => remote,
        Err(error) => return fail("pkg yank", error),
    };
    match remote.yank(&name, &version, &reason) {
        Ok(_) => {
            println!("yanked `{name}` {version}: {reason}");
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg yank", error),
    }
}

pub fn command_owners(arguments: &[String]) -> ExitCode {
    let mut name = None;
    let mut add = None;
    let mut remove = None;
    let mut registry = None;
    let mut json = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--add" => match option_value(arguments, &mut index, "--add") {
                Ok(value) => add = Some(value),
                Err(error) => return usage("pkg owners", error),
            },
            "--remove" => match option_value(arguments, &mut index, "--remove") {
                Ok(value) => remove = Some(value),
                Err(error) => return usage("pkg owners", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg owners", error),
            },
            "--json" => json = true,
            other if other.starts_with('-') => {
                return usage("pkg owners", format!("unknown option `{other}`"))
            }
            value => {
                if name.is_some() {
                    return usage("pkg owners", "pass one package name");
                }
                name = Some(value.to_string());
            }
        }
        index += 1;
    }
    let Some(name) = name else {
        return usage(
            "pkg owners",
            "use `morrow pkg owners NAME [--add USER|--remove USER]`",
        );
    };
    let remote = match remote_for_url(registry.as_deref(), None) {
        Ok(remote) => remote,
        Err(error) => return fail("pkg owners", error),
    };
    let result = if let Some(user) = add {
        remote.edit_owners(&name, "add", &user)
    } else if let Some(user) = remove {
        remote.edit_owners(&name, "remove", &user)
    } else {
        remote
            .package(&name)
            .map(|detail| serde_json::json!({ "name": name, "owners": detail.get("owners") }))
    };
    match result {
        Ok(value) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
            } else if let Some(owners) = value.get("owners").and_then(|v| v.as_array()) {
                let owners: Vec<&str> = owners.iter().filter_map(|v| v.as_str()).collect();
                println!("{name} owners: {}", owners.join(", "));
            }
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg owners", error),
    }
}

// ---------------------------------------------------------------------------
// Accounts
// ---------------------------------------------------------------------------

fn password_from_flag_or_env(password: Option<String>) -> Result<String, String> {
    if let Some(password) = password {
        return Ok(password);
    }
    std::env::var("MORROW_PASSWORD")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "pass --password or set MORROW_PASSWORD".to_string())
}

fn take_password(arguments: &[String], index: &mut usize) -> Result<String, String> {
    option_value(arguments, index, "--password")
}

pub fn command_register(arguments: &[String]) -> ExitCode {
    let mut username = None;
    let mut password = None;
    let mut email = None;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--username" | "-u" => match option_value(arguments, &mut index, "--username") {
                Ok(value) => username = Some(value),
                Err(error) => return usage("pkg register", error),
            },
            "--password" => match take_password(arguments, &mut index) {
                Ok(value) => password = Some(value),
                Err(error) => return usage("pkg register", error),
            },
            "--email" => match option_value(arguments, &mut index, "--email") {
                Ok(value) => email = Some(value),
                Err(error) => return usage("pkg register", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg register", error),
            },
            other => return usage("pkg register", format!("unknown option `{other}`")),
        }
        index += 1;
    }
    let Some(username) = username else {
        return usage("pkg register", "need --username");
    };
    let password = match password_from_flag_or_env(password) {
        Ok(password) => password,
        Err(error) => return usage("pkg register", error),
    };
    let url = match registry {
        Some(url) => normalize_registry_url(&url),
        None => match resolve_registry(None, None) {
            Some(RegistryRef::Url(url)) => url,
            _ => return usage("pkg register", "need --registry http(s)://..."),
        },
    };
    let remote = RemoteRegistry::new(&url, None);
    let value = match remote.register(&username, &password, email.as_deref()) {
        Ok(value) => value,
        Err(error) => return fail("pkg register", error),
    };
    let token = value.get("token").and_then(|v| v.as_str()).unwrap_or("");
    if token.is_empty() {
        return fail("pkg register", "registry did not return a token");
    }
    if let Err(error) = remember_login(&url, token, &username) {
        return fail("pkg register", error);
    }
    println!("registered `{username}` at {url}; token saved");
    ExitCode::SUCCESS
}

pub fn command_login(arguments: &[String]) -> ExitCode {
    let mut username = None;
    let mut password = None;
    let mut token = None;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--username" | "-u" => match option_value(arguments, &mut index, "--username") {
                Ok(value) => username = Some(value),
                Err(error) => return usage("pkg login", error),
            },
            "--password" => match take_password(arguments, &mut index) {
                Ok(value) => password = Some(value),
                Err(error) => return usage("pkg login", error),
            },
            "--token" => match option_value(arguments, &mut index, "--token") {
                Ok(value) => token = Some(value),
                Err(error) => return usage("pkg login", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg login", error),
            },
            other => return usage("pkg login", format!("unknown option `{other}`")),
        }
        index += 1;
    }
    let url = match registry {
        Some(url) => normalize_registry_url(&url),
        None => match resolve_registry(None, None) {
            Some(RegistryRef::Url(url)) => url,
            _ => return usage("pkg login", "need --registry http(s)://..."),
        },
    };
    let (token, username) = if let Some(token) = token {
        let remote = RemoteRegistry::new(&url, Some(token.clone()));
        let me = match remote.me() {
            Ok(me) => me,
            Err(error) => return fail("pkg login", format!("token was not accepted: {error}")),
        };
        let name = me
            .get("user")
            .and_then(|user| user.get("username"))
            .and_then(|value| value.as_str())
            .unwrap_or("user")
            .to_string();
        (token, name)
    } else {
        let Some(username) = username else {
            return usage("pkg login", "need --username and --password, or --token");
        };
        let password = match password_from_flag_or_env(password) {
            Ok(password) => password,
            Err(error) => return usage("pkg login", error),
        };
        let remote = RemoteRegistry::new(&url, None);
        let value = match remote.login(&username, &password) {
            Ok(value) => value,
            Err(error) => return fail("pkg login", error),
        };
        let token = value
            .get("token")
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string();
        if token.is_empty() {
            return fail("pkg login", "registry did not return a token");
        }
        (token, username)
    };
    if let Err(error) = remember_login(&url, &token, &username) {
        return fail("pkg login", error);
    }
    println!("logged in as `{username}` at {url}");
    ExitCode::SUCCESS
}

pub fn command_logout(arguments: &[String]) -> ExitCode {
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg logout", error),
            },
            other => return usage("pkg logout", format!("unknown option `{other}`")),
        }
        index += 1;
    }
    let url = match registry {
        Some(url) => normalize_registry_url(&url),
        None => match resolve_registry(None, None) {
            Some(RegistryRef::Url(url)) => url,
            _ => return usage("pkg logout", "need --registry http(s)://..."),
        },
    };
    match forget_login(&url) {
        Ok(()) => {
            println!("logged out of {url}");
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg logout", error),
    }
}

pub fn command_whoami(arguments: &[String]) -> ExitCode {
    let mut registry = None;
    let mut json = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg whoami", error),
            },
            "--json" => json = true,
            other => return usage("pkg whoami", format!("unknown option `{other}`")),
        }
        index += 1;
    }
    let remote = match remote_for_url(registry.as_deref(), None) {
        Ok(remote) => remote,
        Err(error) => return fail("pkg whoami", error),
    };
    match remote.me() {
        Ok(value) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                );
            } else {
                let user = value.get("user");
                let username = user
                    .and_then(|user| user.get("username"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("?");
                println!("user: {username}");
                if let Some(email) = user
                    .and_then(|user| user.get("email"))
                    .and_then(|v| v.as_str())
                {
                    println!("email: {email}");
                }
                if let Some(orgs) = user
                    .and_then(|user| user.get("organizations"))
                    .and_then(|v| v.as_array())
                {
                    let names: Vec<&str> = orgs.iter().filter_map(|v| v.as_str()).collect();
                    if !names.is_empty() {
                        println!("organizations: {}", names.join(", "));
                    }
                }
                if let Some(packages) = value.get("packages").and_then(|v| v.as_array()) {
                    if packages.is_empty() {
                        println!("packages: none");
                    } else {
                        println!("packages:");
                        for package in packages {
                            println!(
                                "  {} {}",
                                package.get("name").and_then(|v| v.as_str()).unwrap_or("?"),
                                package
                                    .get("latest_version")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("-")
                            );
                        }
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg whoami", error),
    }
}

pub fn command_token(arguments: &[String]) -> ExitCode {
    let Some(subcommand) = arguments.first().map(String::as_str) else {
        return usage(
            "pkg token",
            "use `morrow pkg token create --label NAME` or `morrow pkg token revoke ID`",
        );
    };
    match subcommand {
        "create" => {
            let mut username = None;
            let mut password = None;
            let mut label = "cli".to_string();
            let mut registry = None;
            let mut index = 1;
            while index < arguments.len() {
                match arguments[index].as_str() {
                    "--username" | "-u" => {
                        match option_value(arguments, &mut index, "--username") {
                            Ok(value) => username = Some(value),
                            Err(error) => return usage("pkg token", error),
                        }
                    }
                    "--password" => match take_password(arguments, &mut index) {
                        Ok(value) => password = Some(value),
                        Err(error) => return usage("pkg token", error),
                    },
                    "--label" => match option_value(arguments, &mut index, "--label") {
                        Ok(value) => label = value,
                        Err(error) => return usage("pkg token", error),
                    },
                    "--registry" => match option_value(arguments, &mut index, "--registry") {
                        Ok(value) => registry = Some(value),
                        Err(error) => return usage("pkg token", error),
                    },
                    other => return usage("pkg token", format!("unknown option `{other}`")),
                }
                index += 1;
            }
            let Some(username) = username else {
                return usage("pkg token create", "need --username");
            };
            let password = match password_from_flag_or_env(password) {
                Ok(password) => password,
                Err(error) => return usage("pkg token create", error),
            };
            let url = match registry {
                Some(url) => normalize_registry_url(&url),
                None => match resolve_registry(None, None) {
                    Some(RegistryRef::Url(url)) => url,
                    _ => return usage("pkg token create", "need --registry http(s)://..."),
                },
            };
            let remote = RemoteRegistry::new(&url, None);
            match remote.create_token(&username, &password, &label) {
                Ok(value) => {
                    println!(
                        "token: {}",
                        value.get("token").and_then(|v| v.as_str()).unwrap_or("")
                    );
                    println!(
                        "id: {}",
                        value.get("token_id").and_then(|v| v.as_str()).unwrap_or("")
                    );
                    println!("label: {label} (store it now; the server keeps only a hash)");
                    ExitCode::SUCCESS
                }
                Err(error) => fail("pkg token", error),
            }
        }
        "revoke" => {
            let Some(id) = arguments.get(1) else {
                return usage("pkg token revoke", "need a token id");
            };
            let remote = match remote_for_url(None, None) {
                Ok(remote) => remote,
                Err(error) => return fail("pkg token", error),
            };
            match crate::registry::http_request(
                "DELETE",
                &format!("{}/api/v1/tokens/{}", remote.url, id),
                remote.token.as_deref(),
                &[],
                None,
            ) {
                Ok(response) => match response.require_success() {
                    Ok(()) => {
                        println!("revoked token `{id}`");
                        ExitCode::SUCCESS
                    }
                    Err(error) => fail("pkg token", error),
                },
                Err(error) => fail("pkg token", error),
            }
        }
        other => usage("pkg token", format!("unknown subcommand `{other}`")),
    }
}

pub fn command_report(arguments: &[String]) -> ExitCode {
    let mut target = None;
    let mut message = None;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--message" => match option_value(arguments, &mut index, "--message") {
                Ok(value) => message = Some(value),
                Err(error) => return usage("pkg report", error),
            },
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(value),
                Err(error) => return usage("pkg report", error),
            },
            other if other.starts_with('-') => {
                return usage("pkg report", format!("unknown option `{other}`"))
            }
            value => {
                if target.is_some() {
                    return usage("pkg report", "pass one package name");
                }
                target = Some(value.to_string());
            }
        }
        index += 1;
    }
    let (Some(target), Some(message)) = (target, message) else {
        return usage(
            "pkg report",
            "use `morrow pkg report NAME[@VERSION] --message TEXT`",
        );
    };
    let (name, version) = match parse_name_version(&target) {
        Ok(value) => value,
        Err(error) => return usage("pkg report", error),
    };
    let remote = match remote_for_url(registry.as_deref(), None) {
        Ok(remote) => remote,
        Err(error) => return fail("pkg report", error),
    };
    match remote.report(&name, version.as_deref(), &message) {
        Ok(value) => {
            println!(
                "reported `{name}` (report {})",
                value.get("id").and_then(|v| v.as_str()).unwrap_or("?")
            );
            ExitCode::SUCCESS
        }
        Err(error) => fail("pkg report", error),
    }
}

pub fn print_pkg_help() {
    println!(
        "morrow pkg — packages, registries and accounts\n\n\
         Usage: morrow pkg <command> [options]\n\n\
         Packages:\n\
           search [TEXT] [--kind K] [--category C] [--owner U] [--json]\n\
           info NAME[@VERSION] [--json]        show metadata, versions and dependencies\n\
           download NAME[@VERSION] [-o PATH]   download one package archive\n\
           install [DIR] [--offline]           resolve dependencies, write morrow.lock\n\
           add NAME|--path DIR|--git URL [--dev] [--version V]\n\
           remove NAME [--dev]\n\
           update                              refresh registry dependencies\n\
           tree [--json]                       show the resolved dependency tree\n\
           publish [DIR] [--dry-run] [--sign KEYFILE] [--token TOKEN]\n\
           verify FILE [--signature FILE] [--public-key HEX]\n\
           yank NAME@VERSION --reason TEXT\n\
           owners NAME [--add USER | --remove USER]\n\
           report NAME[@VERSION] --message TEXT\n\n\
         Keys:\n\
           keygen [-o morrow.key]              create an Ed25519 signing key\n\
           sign FILE --key KEYFILE [-o FILE]   write a detached signature\n\n\
         Accounts (remote registries):\n\
           register --username U --password P [--email E]\n\
           login --username U --password P | --token TOKEN\n\
           logout\n\
           whoami [--json]\n\
           token create --username U --password P [--label L]\n\
           token revoke ID\n\n\
         Registry selection: --registry URL|DIR, MORROW_REGISTRY, then the saved\n\
         default registry. Tokens: --token, MORROW_TOKEN, then saved login."
    );
}

pub fn command_pkg(arguments: &[String]) -> ExitCode {
    let Some(subcommand) = arguments.first().map(String::as_str) else {
        print_pkg_help();
        return ExitCode::from(2);
    };
    let rest = &arguments[1..];
    match subcommand {
        "help" | "--help" | "-h" => {
            print_pkg_help();
            ExitCode::SUCCESS
        }
        "install" => command_install(rest),
        "add" => command_add(rest),
        "remove" | "rm" => command_remove(rest),
        "update" | "upgrade" => command_update(rest),
        "publish" => command_package_publish(rest, "pkg publish"),
        "search" | "list" => command_search(rest),
        "info" | "show" => command_info(rest),
        "download" => command_download(rest),
        "tree" | "deps" => command_tree(rest),
        "keygen" => command_keygen(rest),
        "sign" => command_sign(rest),
        "verify" => command_verify(rest),
        "yank" => command_yank(rest),
        "owners" => command_owners(rest),
        "login" => command_login(rest),
        "logout" => command_logout(rest),
        "register" => command_register(rest),
        "whoami" => command_whoami(rest),
        "token" => command_token(rest),
        "report" => command_report(rest),
        other => usage(
            "pkg",
            format!("unknown subcommand `{other}`; run `morrow pkg help`"),
        ),
    }
}
