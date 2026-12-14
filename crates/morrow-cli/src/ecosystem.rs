//! Package, dependency, registry and plugin commands for the Morrow CLI.
//!
//! The network registry is not implemented in this client. Local path
//! dependencies, a local registry directory (`MORROW_REGISTRY`) and local
//! publishing are real; commands that need a hosted registry fail clearly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use morrow_cli::{
    analyze, analyze_library, bytecode_image, collect_assets, read_source, resolve_main_path,
};
use morrow_package::{
    generate_header, validate_docs, DependencyRepresentation, DependencySpec, PackageBuilder,
    PackageInfo, PackageManifest, PackageReader, ProjectType, MANIFEST_FILE,
};

use crate::plugins;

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

fn project_root(argument: Option<&str>) -> Result<PathBuf, String> {
    let root = PathBuf::from(argument.unwrap_or("."));
    if !root.is_dir() {
        return Err(format!("`{}` is not a directory", root.display()));
    }
    Ok(root)
}

fn manifest_path(root: &Path) -> PathBuf {
    root.join(MANIFEST_FILE)
}

fn load_manifest(root: &Path) -> Result<PackageManifest, String> {
    PackageManifest::load(&manifest_path(root))
        .map_err(|error| format!("cannot load `{}`: {error}", manifest_path(root).display()))
}

fn source_path(root: &Path, kind: ProjectType) -> Option<PathBuf> {
    let candidates: &[&str] = match kind {
        ProjectType::Application => &["src/main.morrow", "main.morrow"],
        ProjectType::Library => &["src/lib.morrow", "src/main.morrow", "lib.morrow"],
        ProjectType::NativeLibrary | ProjectType::Toolchain => &[],
    };
    candidates
        .iter()
        .map(|path| root.join(path))
        .find(|path| path.is_file())
}

pub fn command_package(arguments: &[String]) -> ExitCode {
    let mut root = None;
    let mut output = None;
    let mut store = false;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--out" | "-o" => match option_value(arguments, &mut index, "--out") {
                Ok(value) => output = Some(PathBuf::from(value)),
                Err(error) => return usage("package", error),
            },
            "--store" | "--no-compress" => store = true,
            other if other.starts_with('-') => {
                return usage("package", format!("unknown option `{other}`"))
            }
            value => {
                if root.is_some() {
                    return usage("package", "pass one project directory");
                }
                root = Some(value.to_string());
            }
        }
        index += 1;
    }
    let root = match project_root(root.as_deref()) {
        Ok(root) => root,
        Err(error) => return usage("package", error),
    };
    match build_project_package(&root, output.as_deref(), store, 0, &mut BTreeSet::new()) {
        Ok((path, report)) => {
            println!(
                "packaged `{}`: {} entries, {} bytes ({} compressed, {} deduplicated)",
                path.display(),
                report.entries,
                report.raw_bytes,
                report.compressed_entries,
                report.deduplicated_entries
            );
            println!("sha256: {}", report.package_hash_hex);
            ExitCode::SUCCESS
        }
        Err(error) => fail("package", error),
    }
}

/// Build a package from a project. The output path defaults to
/// `<name>-<version>.mpk` in the project root.
fn build_project_package(
    root: &Path,
    output: Option<&Path>,
    store: bool,
    depth: usize,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<(PathBuf, morrow_package::PackageReport), String> {
    if depth > 16 {
        return Err("dependency nesting is deeper than 16 packages".into());
    }
    let canonical = root
        .canonicalize()
        .map_err(|error| format!("cannot resolve `{}`: {error}", root.display()))?;
    if !seen.insert(canonical.clone()) {
        return Err(format!("dependency cycle contains `{}`", root.display()));
    }
    let result = build_project_package_inner(root, output, store, depth, seen);
    seen.remove(&canonical);
    result
}

fn build_project_package_inner(
    root: &Path,
    output: Option<&Path>,
    store: bool,
    depth: usize,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<(PathBuf, morrow_package::PackageReport), String> {
    let manifest = load_manifest(root)?;
    let mut builder = PackageBuilder::new(manifest.clone());
    builder.set_compression(!store);

    if matches!(
        manifest.package.kind,
        ProjectType::Application | ProjectType::Library
    ) {
        let source_path = source_path(root, manifest.package.kind).ok_or_else(|| {
            format!(
                "{} project needs `src/main.morrow` or `src/lib.morrow`",
                manifest.package.kind
            )
        })?;
        let source_name = source_path.display().to_string();
        let source = read_source(&source_name)?;
        let analysis = if manifest.package.kind == ProjectType::Library {
            analyze_library(&source)
        } else {
            analyze(&source)
        };
        if analysis.has_errors() {
            return Err(analysis.render(&source_name, &source));
        }
        let resource_dirs = ["resources", "assets"]
            .into_iter()
            .map(|name| root.join(name))
            .filter(|path| path.is_dir())
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>();
        let assets = collect_assets(&[], &resource_dirs)?;
        let image = bytecode_image(
            &source_name,
            source.len(),
            &analysis.program,
            &analysis.types,
            assets,
        )?;
        let bytecode_name = if manifest.package.kind == ProjectType::Library {
            "bytecode/lib.mbc"
        } else {
            "bytecode/main.mbc"
        };
        builder.add_bytes(bytecode_name, image);
        let header = generate_header(&manifest, &analysis.program, &source)
            .map_err(|error| format!("cannot generate Morrow header: {error}"))?;
        for warning in validate_docs(&header) {
            eprintln!("warning[D001]: {}: {}", warning.item, warning.message);
        }
        builder.add_bytes(
            format!("headers/{}.mh", manifest.package.name),
            header
                .to_json_pretty()
                .map_err(|error| format!("cannot encode header: {error}"))?
                .into_bytes(),
        );
        builder.add_bytes(
            format!("docs/{}.md", manifest.package.name),
            header.to_markdown().into_bytes(),
        );
    }

    for directory in ["resources", "assets", "docs", "native", "headers", "bin"] {
        let path = root.join(directory);
        if path.is_dir() {
            add_tree(&mut builder, root, &path, directory)?;
        }
    }
    for file in [
        "README.md",
        "LICENSE",
        "LICENSE.md",
        "plugin.toml",
        "morrow.lock",
    ] {
        let path = root.join(file);
        if path.is_file() {
            builder
                .add_file(file, &path)
                .map_err(|error| error.to_string())?;
        }
    }

    for (name, spec) in &manifest.dependencies {
        let (bytes, dependency_manifest) = resolve_dependency(root, name, spec, depth, seen)?;
        if dependency_manifest.package.name != *name {
            return Err(format!(
                "dependency `{name}` resolves to package `{}`",
                dependency_manifest.package.name
            ));
        }
        match spec.representation {
            DependencyRepresentation::Nested => builder
                .add_dependency_archive(name, bytes)
                .map_err(|error| format!("dependency `{name}`: {error}"))?,
            DependencyRepresentation::Extracted => {
                let reader = PackageReader::from_bytes(bytes)
                    .map_err(|error| format!("dependency `{name}`: {error}"))?;
                builder
                    .add_extracted_dependency(name, &reader)
                    .map_err(|error| format!("dependency `{name}`: {error}"))?;
            }
        }
    }

    let metadata = format!(
        "format = \"mpk-{}.{}\"\ntool = \"morrow 0.4.0\"\nname = \"{}\"\nversion = \"{}\"\nkind = \"{}\"\n",
        morrow_package::FORMAT_MAJOR,
        morrow_package::FORMAT_MINOR,
        manifest.package.name,
        manifest.package.version,
        manifest.package.kind
    );
    builder.add_bytes("metadata/package.toml", metadata.into_bytes());

    let output = output.map(Path::to_path_buf).unwrap_or_else(|| {
        root.join(format!(
            "{}-{}.mpk",
            manifest.package.name, manifest.package.version
        ))
    });
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create `{}`: {error}", parent.display()))?;
    }
    let report = builder
        .write(&output)
        .map_err(|error| format!("cannot write `{}`: {error}", output.display()))?;
    Ok((output, report))
}

fn add_tree(
    builder: &mut PackageBuilder,
    root: &Path,
    directory: &Path,
    prefix: &str,
) -> Result<(), String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".git" || name == "target" || name == ".morrow" {
            continue;
        }
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        if metadata.is_dir() {
            add_tree(builder, root, &path, &format!("{prefix}/{name}"))?;
        } else if metadata.is_file() {
            let relative = path
                .strip_prefix(root)
                .map_err(|_| format!("`{}` is outside the project", path.display()))?
                .to_string_lossy()
                .replace('\\', "/");
            builder
                .add_file(relative, &path)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn resolve_dependency(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
    depth: usize,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<(Vec<u8>, PackageManifest), String> {
    if let Some(path) = &spec.path {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        if path.is_file() {
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
            let reader = PackageReader::from_bytes(bytes.clone())
                .map_err(|error| format!("dependency `{name}`: {error}"))?;
            return Ok((bytes, reader.manifest().clone()));
        }
        if path.is_dir() {
            let temp = dependency_temp(name);
            let result = build_project_package(&path, Some(&temp), false, depth + 1, seen);
            let bytes = match result {
                Ok(_) => std::fs::read(&temp)
                    .map_err(|error| format!("cannot read `{}`: {error}", temp.display())),
                Err(error) => Err(error),
            };
            let _ = std::fs::remove_file(&temp);
            let bytes = bytes?;
            let reader = PackageReader::from_bytes(bytes.clone())
                .map_err(|error| format!("dependency `{name}`: {error}"))?;
            return Ok((bytes, reader.manifest().clone()));
        }
        return Err(format!(
            "dependency `{name}` path `{}` is neither a package nor a directory",
            path.display()
        ));
    }
    let registry = spec
        .registry
        .as_deref()
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("MORROW_REGISTRY").map(PathBuf::from));
    if let Some(registry) = registry {
        let found = find_registry_package(&registry, name, spec.version.as_deref())?;
        let bytes = std::fs::read(&found)
            .map_err(|error| format!("cannot read `{}`: {error}", found.display()))?;
        let reader = PackageReader::from_bytes(bytes.clone())
            .map_err(|error| format!("dependency `{name}`: {error}"))?;
        return Ok((bytes, reader.manifest().clone()));
    }
    if spec.git.is_some() {
        return Err(format!(
            "dependency `{name}` uses git, which this client does not fetch; clone it and use a path dependency"
        ));
    }
    Err(format!(
        "dependency `{name}` has no local path and no registry is configured; set MORROW_REGISTRY or use a path dependency"
    ))
}

fn dependency_temp(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let safe = name.replace(|character: char| !character.is_ascii_alphanumeric(), "-");
    std::env::temp_dir().join(format!(
        "morrow-dep-{}-{safe}-{}.mpk",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ))
}

fn parse_version(text: &str) -> (u64, u64, u64) {
    let mut parts = text
        .trim_start_matches(|character: char| !character.is_ascii_digit())
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty());
    let major = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let patch = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    (major, minor, patch)
}

fn version_satisfies(version: &str, requirement: Option<&str>) -> bool {
    let Some(requirement) = requirement else {
        return true;
    };
    let requirement = requirement.trim();
    if requirement.is_empty() || requirement == "*" {
        return true;
    }
    let operator = requirement
        .chars()
        .next()
        .filter(|ch| matches!(ch, '^' | '~' | '='));
    let body = requirement.trim_start_matches(['^', '~', '=']);
    let wanted = parse_version(body);
    let found = parse_version(version);
    let parts = body.matches('.').count();
    if operator == Some('=') || (operator.is_none() && parts >= 2) {
        return found == wanted;
    }
    match operator {
        Some('^') if wanted.0 > 0 => found >= wanted && found.0 == wanted.0,
        Some('^') if wanted.1 > 0 => found >= wanted && found.0 == wanted.0 && found.1 == wanted.1,
        Some('^') => found == wanted,
        Some('~') if parts >= 2 => found >= wanted && found.0 == wanted.0 && found.1 == wanted.1,
        Some('~') => found >= wanted && found.0 == wanted.0,
        _ if parts == 1 => found.0 == wanted.0 && found.1 == wanted.1,
        _ if parts >= 2 => found == wanted,
        _ => found.0 == wanted.0,
    }
}

fn find_registry_package(
    registry: &Path,
    name: &str,
    requirement: Option<&str>,
) -> Result<PathBuf, String> {
    if !registry.is_dir() {
        return Err(format!(
            "registry `{}` is not a directory",
            registry.display()
        ));
    }
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(registry)
        .map_err(|error| format!("cannot read registry `{}`: {error}", registry.display()))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
            continue;
        }
        let Ok(reader) = PackageReader::open(&path) else {
            continue;
        };
        let package = reader.package_info();
        if package.name == name && version_satisfies(&package.version, requirement) {
            candidates.push((
                parse_version(&package.version),
                package.version.clone(),
                path,
            ));
        }
    }
    candidates.sort();
    candidates.pop().map(|(_, _, path)| path).ok_or_else(|| {
        format!(
            "no package `{name}` matches {requirement:?} in `{}`",
            registry.display()
        )
    })
}

pub fn command_inspect(arguments: &[String]) -> ExitCode {
    let mut package = None;
    let mut list = false;
    let mut verify = false;
    for argument in arguments {
        match argument.as_str() {
            "--list" | "-l" => list = true,
            "--verify" => verify = true,
            other if other.starts_with('-') => {
                return usage("inspect", format!("unknown option `{other}`"))
            }
            value => {
                if package.is_some() {
                    return usage("inspect", "pass one package");
                }
                package = Some(value.to_string());
            }
        }
    }
    let Some(package) = package else {
        return usage("inspect", "need a `.mpk` file");
    };
    let reader = match PackageReader::open(Path::new(&package)) {
        Ok(reader) => reader,
        Err(error) => return fail("inspect", error),
    };
    if verify {
        if let Err(error) = reader.validate() {
            return fail("inspect", error);
        }
    }
    let info = reader.package_info();
    println!("package: {} {}", info.name, info.version);
    println!("kind: {}", info.kind);
    println!(
        "format: {}.{}",
        morrow_package::FORMAT_MAJOR,
        morrow_package::FORMAT_MINOR
    );
    println!("sha256: {}", reader.package_hash_hex());
    println!("entries: {}", reader.entry_paths().len());
    if !reader.manifest().dependencies.is_empty() {
        println!("dependencies:");
        for (name, spec) in &reader.manifest().dependencies {
            let representation = match spec.representation {
                DependencyRepresentation::Nested => "nested",
                DependencyRepresentation::Extracted => "extracted",
            };
            println!("  {name} ({representation})");
        }
    }
    if list {
        for path in reader.entry_paths() {
            if let Some(meta) = reader.entry_meta(&path) {
                println!("  {path}\t{}\t{}", meta.original_len, meta.method.as_str());
            }
        }
    }
    ExitCode::SUCCESS
}

pub fn command_add(arguments: &[String]) -> ExitCode {
    let mut dev = false;
    let mut path = None;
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
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(PathBuf::from(value)),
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
                version: None,
                ..DependencySpec::default()
            },
        )
    } else {
        let Some(name) = name else {
            return usage("add", "need a package name or --path DIR");
        };
        let registry = registry.or_else(|| std::env::var_os("MORROW_REGISTRY").map(PathBuf::from));
        let Some(registry) = registry else {
            return fail(
                "add",
                "no registry configured; use `--path DIR`, `--registry DIR`, or set MORROW_REGISTRY",
            );
        };
        let found = match find_registry_package(&registry, &name, version.as_deref()) {
            Ok(found) => found,
            Err(error) => return fail("add", error),
        };
        let reader = match PackageReader::open(&found) {
            Ok(reader) => reader,
            Err(error) => return fail("add", error),
        };
        let resolved = reader.package_info().version.clone();
        (
            name,
            DependencySpec {
                // A normal `add` allows compatible updates. An explicit
                // `--version` is stored exactly as the user wrote it.
                version: Some(version.unwrap_or_else(|| format!("^{resolved}"))),
                registry: Some(registry.to_string_lossy().to_string()),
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
        "added {} {} `{}`",
        if dev {
            "development dependency"
        } else {
            "dependency"
        },
        if dev { "(dev)" } else { "" },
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
    if !manifest.remove_dependency(&name, dev) {
        return fail("remove", format!("`{name}` is not a dependency"));
    }
    if let Err(error) = std::fs::write(
        manifest_path(&root),
        manifest.to_toml_string().unwrap_or_default(),
    ) {
        return fail("remove", format!("cannot write manifest: {error}"));
    }
    println!("removed dependency `{name}`");
    ExitCode::SUCCESS
}

pub fn command_install(arguments: &[String]) -> ExitCode {
    let mut root = None;
    for argument in arguments {
        if argument.starts_with('-') {
            return usage("install", format!("unknown option `{argument}`"));
        }
        if root.is_some() {
            return usage("install", "pass one project directory");
        }
        root = Some(argument.to_string());
    }
    let root = match project_root(root.as_deref()) {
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
    let locked = match read_lockfile(&root.join("morrow.lock")) {
        Ok(locked) => locked,
        Err(error) => return fail("install", error),
    };
    let mut lock = String::from("version = 1\n");
    let mut seen = BTreeSet::new();
    for (name, spec) in &manifest.dependencies {
        // A lockfile pins registry packages. Path dependencies stay live so a
        // local edit takes effect without editing the lockfile by hand.
        let mut resolve_spec = spec.clone();
        let mut expected_hash = None;
        if spec.path.is_none() {
            if let Some(entry) = locked.get(name) {
                if version_satisfies(&entry.version, spec.version.as_deref()) {
                    resolve_spec.version = Some(format!("={}", entry.version));
                    expected_hash = Some(entry.sha256.clone());
                }
            }
        }
        let (bytes, dependency_manifest) =
            match resolve_dependency(&root, name, &resolve_spec, 0, &mut seen) {
                Ok(value) => value,
                Err(error) => return fail("install", error),
            };
        let path = cache.join(format!("{name}.mpk"));
        if let Err(error) = std::fs::write(&path, &bytes) {
            return fail("install", format!("cannot cache `{name}`: {error}"));
        }
        let reader = match PackageReader::open(&path) {
            Ok(reader) => reader,
            Err(error) => return fail("install", error),
        };
        if let Err(error) = reader.validate() {
            return fail("install", error);
        }
        if let Some(expected) = expected_hash {
            if reader.package_hash_hex() != expected {
                return fail(
                    "install",
                    format!(
                        "locked package `{name}` has a different hash; delete morrow.lock or run `morrow update`"
                    ),
                );
            }
        }
        lock.push_str(&format!(
            "\n[[package]]\nname = \"{}\"\nversion = \"{}\"\nsource = \"{}\"\nsha256 = \"{}\"\n",
            name,
            dependency_manifest.package.version,
            spec.path
                .as_ref()
                .map(|path| path.display().to_string())
                .or_else(|| spec.registry.clone())
                .unwrap_or_else(|| "registry".into()),
            reader.package_hash_hex()
        ));
        println!("cached `{name}` {}", dependency_manifest.package.version);
    }
    if let Err(error) = std::fs::write(root.join("morrow.lock"), lock) {
        return fail("install", format!("cannot write lockfile: {error}"));
    }
    println!("wrote morrow.lock");
    ExitCode::SUCCESS
}

#[derive(Clone)]
struct LockEntry {
    version: String,
    sha256: String,
}

fn unquote(value: &str) -> Option<String> {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .map(str::to_string)
}

/// Read the small, controlled lockfile format without a TOML dependency.
/// Unknown keys are ignored; a malformed known key is an error so a damaged
/// lock cannot silently turn into a fresh resolve.
fn read_lockfile(path: &Path) -> Result<BTreeMap<String, LockEntry>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(format!("cannot read `{}`: {error}", path.display())),
    };
    let mut entries = BTreeMap::new();
    let mut name = None;
    let mut version = None;
    let mut sha256 = None;
    let flush = |entries: &mut BTreeMap<String, LockEntry>,
                 name: &mut Option<String>,
                 version: &mut Option<String>,
                 sha256: &mut Option<String>|
     -> Result<(), String> {
        let Some(current_name) = name.take() else {
            version.take();
            sha256.take();
            return Ok(());
        };
        let Some(current_version) = version.take() else {
            return Err(format!("lockfile entry `{current_name}` has no version"));
        };
        let Some(current_sha) = sha256.take() else {
            return Err(format!("lockfile entry `{current_name}` has no sha256"));
        };
        entries.insert(
            current_name,
            LockEntry {
                version: current_version,
                sha256: current_sha,
            },
        );
        Ok(())
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line == "version = 1" {
            continue;
        }
        if line == "[[package]]" {
            flush(&mut entries, &mut name, &mut version, &mut sha256)?;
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
            _ => {}
        }
    }
    flush(&mut entries, &mut name, &mut version, &mut sha256)?;
    Ok(entries)
}

pub fn command_publish(arguments: &[String]) -> ExitCode {
    let mut root = None;
    let mut dry_run = false;
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--dry-run" => dry_run = true,
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(PathBuf::from(value)),
                Err(error) => return usage("publish", error),
            },
            other if other.starts_with('-') => {
                return usage("publish", format!("unknown option `{other}`"))
            }
            value => {
                if root.is_some() {
                    return usage("publish", "pass one project directory");
                }
                root = Some(value.to_string());
            }
        }
        index += 1;
    }
    let root = match project_root(root.as_deref()) {
        Ok(root) => root,
        Err(error) => return usage("publish", error),
    };
    let temp = root.join(".morrow/publish.mpk");
    if let Some(parent) = temp.parent() {
        if let Err(error) = std::fs::create_dir_all(parent) {
            return fail("publish", format!("cannot create build directory: {error}"));
        }
    }
    let (built, report) =
        match build_project_package(&root, Some(&temp), false, 0, &mut BTreeSet::new()) {
            Ok(value) => value,
            Err(error) => return fail("publish", error),
        };
    let manifest = match load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => return fail("publish", error),
    };
    println!(
        "validated `{}` {}: {} entries, sha256 {}",
        manifest.package.name, manifest.package.version, report.entries, report.package_hash_hex
    );
    if dry_run {
        let _ = std::fs::remove_file(&built);
        println!("dry run: nothing was published");
        return ExitCode::SUCCESS;
    }
    let registry = registry.or_else(|| std::env::var_os("MORROW_REGISTRY").map(PathBuf::from));
    let Some(registry) = registry else {
        let _ = std::fs::remove_file(&built);
        return fail(
            "publish",
            "the hosted Morrow registry is not implemented in this client; set MORROW_REGISTRY or use --registry for a local registry",
        );
    };
    if let Err(error) = std::fs::create_dir_all(&registry) {
        return fail("publish", format!("cannot create registry: {error}"));
    }
    let destination = registry.join(format!(
        "{}-{}.mpk",
        manifest.package.name, manifest.package.version
    ));
    if destination.exists() {
        let _ = std::fs::remove_file(&built);
        return fail(
            "publish",
            format!(
                "`{}` already exists; published versions are immutable",
                destination.display()
            ),
        );
    }
    let result = std::fs::copy(&built, &destination)
        .map(|_| destination.clone())
        .map_err(|error| format!("cannot publish: {error}"));
    let _ = std::fs::remove_file(&built);
    match result {
        Ok(path) => {
            println!("published to `{}`", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => fail("publish", error),
    }
}

pub fn command_search(arguments: &[String]) -> ExitCode {
    let mut query = String::new();
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(PathBuf::from(value)),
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
    let registry = registry
        .or_else(|| std::env::var_os("MORROW_REGISTRY").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    let Ok(entries) = std::fs::read_dir(&registry) else {
        return fail(
            "search",
            format!("cannot read registry `{}`", registry.display()),
        );
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mpk") {
            continue;
        }
        let Ok(reader) = PackageReader::open(&path) else {
            continue;
        };
        let info = reader.package_info();
        let haystack = format!(
            "{} {} {}",
            info.name,
            info.version,
            info.description.clone().unwrap_or_default()
        )
        .to_lowercase();
        if query.is_empty() || haystack.contains(&query.to_lowercase()) {
            found.push((
                info.name.clone(),
                info.version.clone(),
                info.description.clone().unwrap_or_default(),
            ));
        }
    }
    found.sort();
    for (name, version, description) in found {
        println!("{name} {version}\t{description}");
    }
    ExitCode::SUCCESS
}

pub fn command_plugin(arguments: &[String]) -> ExitCode {
    let Some(subcommand) = arguments.first().map(String::as_str) else {
        return usage(
            "plugin",
            "use `morrow plugin list|install DIR|remove NAME|info NAME`",
        );
    };
    match subcommand {
        "list" => match plugins::discover() {
            Ok(found) => {
                for plugin in found {
                    println!(
                        "{} {} (API {}) [{}]",
                        plugin.name,
                        plugin.version,
                        plugin.api,
                        plugin.permissions.join(", ")
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => fail("plugin", error),
        },
        "install" => {
            let mut source = None;
            let mut force = false;
            for argument in &arguments[1..] {
                match argument.as_str() {
                    "--force" => force = true,
                    other if other.starts_with('-') => {
                        return usage("plugin install", format!("unknown option `{other}`"))
                    }
                    value => source = Some(value.to_string()),
                }
            }
            let Some(source) = source else {
                return usage("plugin install", "need a plugin directory or `.mpk`");
            };
            let directory = PathBuf::from(&source);
            if directory.extension().and_then(|value| value.to_str()) == Some("mpk") {
                let temporary = std::env::temp_dir()
                    .join(format!("morrow-plugin-extract-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&temporary);
                let reader = match PackageReader::open(&directory) {
                    Ok(reader) => reader,
                    Err(error) => return fail("plugin install", error),
                };
                for path in reader.entry_paths() {
                    let Ok(bytes) = reader.read(&path) else {
                        return fail("plugin install", format!("cannot read `{path}`"));
                    };
                    let destination = temporary.join(&path);
                    if let Some(parent) = destination.parent() {
                        if let Err(error) = std::fs::create_dir_all(parent) {
                            return fail("plugin install", format!("cannot extract: {error}"));
                        }
                    }
                    if let Err(error) = std::fs::write(&destination, bytes) {
                        return fail("plugin install", format!("cannot extract: {error}"));
                    }
                }
                let result = if force {
                    plugins::install_with(&temporary, true)
                } else {
                    plugins::install(&temporary)
                };
                let _ = std::fs::remove_dir_all(&temporary);
                match result {
                    Ok(plugin) => {
                        mark_plugin_entry_executable(&plugin);
                        println!("installed plugin `{}` {}", plugin.name, plugin.version);
                        ExitCode::SUCCESS
                    }
                    Err(error) => fail("plugin install", error),
                }
            } else {
                let result = if force {
                    plugins::install_with(&directory, true)
                } else {
                    plugins::install(&directory)
                };
                match result {
                    Ok(plugin) => {
                        println!("installed plugin `{}` {}", plugin.name, plugin.version);
                        ExitCode::SUCCESS
                    }
                    Err(error) => fail("plugin install", error),
                }
            }
        }
        "remove" => {
            let Some(name) = arguments.get(1) else {
                return usage("plugin remove", "need a plugin name");
            };
            match plugins::remove(name) {
                Ok(()) => {
                    println!("removed plugin `{name}`");
                    ExitCode::SUCCESS
                }
                Err(error) => fail("plugin", error),
            }
        }
        "info" => {
            let Some(name) = arguments.get(1) else {
                return usage("plugin info", "need a plugin name");
            };
            match plugins::discover().and_then(|found| {
                plugins::find(&found, name).cloned().ok_or_else(|| {
                    plugins::PluginError::NotFound(format!("plugin `{name}` is not installed"))
                })
            }) {
                Ok(plugin) => {
                    println!("name: {}", plugin.name);
                    println!("version: {}", plugin.version);
                    println!("api: {}", plugin.api);
                    println!("entry: {}", plugin.entry.display());
                    println!("permissions: {}", plugin.permissions.join(", "));
                    println!("home: {}", plugin.home.display());
                    ExitCode::SUCCESS
                }
                Err(error) => fail("plugin", error),
            }
        }
        other => usage("plugin", format!("unknown subcommand `{other}`")),
    }
}

fn mark_plugin_entry_executable(plugin: &plugins::Plugin) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = plugin.home.join(&plugin.entry);
        if let Ok(metadata) = std::fs::metadata(&path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(permissions.mode() | 0o111);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
}

/// Try to dispatch an unknown top-level command to an installed plugin.
/// Returns `None` when no plugin has that name.
pub fn try_run_plugin(command: &str, arguments: &[String]) -> Option<ExitCode> {
    let found = plugins::discover().ok()?;
    let plugin = plugins::find(&found, command)?.clone();
    let project = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let grants = PackageManifest::load(&project.join(MANIFEST_FILE))
        .map(|manifest| manifest.plugin_grants)
        .unwrap_or_default();
    match plugins::run(&plugin, arguments, &project, &grants) {
        Ok(code) => Some(ExitCode::from(code.clamp(0, 255) as u8)),
        Err(error) => Some(fail(command, error)),
    }
}

pub fn plugin_help_lines() -> Vec<String> {
    plugins::discover()
        .map(|found| plugins::help_lines(&found))
        .unwrap_or_default()
}

/// Read a package header without a project. Used by `morrow doc --from-header`.
pub fn read_header(path: &Path) -> Result<morrow_package::ApiHeader, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    morrow_package::ApiHeader::from_json(&text)
        .map_err(|error| format!("cannot read header `{}`: {error}", path.display()))
}

/// Find the nearest `morrow.toml` above a source file. `morrow doc` may be
/// called with `src/main.morrow` from anywhere, so the current directory is not
/// a reliable project root.
fn manifest_for_source(path: &Path) -> Option<PackageManifest> {
    let mut directory = path.parent()?;
    loop {
        let candidate = directory.join(MANIFEST_FILE);
        if candidate.is_file() {
            return PackageManifest::load(&candidate).ok();
        }
        directory = directory.parent()?;
    }
}

/// A small helper for `morrow doc`: build a header from a source file.
pub fn header_for_source(
    path: &str,
    source: &str,
    analysis: &Analysis,
    package: PackageInfo,
) -> Result<morrow_package::ApiHeader, String> {
    let text = format!(
        "[package]\nname = \"{}\"\nversion = \"{}\"\nkind = \"{}\"\n",
        package.name, package.version, package.kind
    );
    let manifest = PackageManifest::parse(&text)
        .map_err(|error| format!("{path}: cannot build package metadata: {error}"))?;
    generate_header(&manifest, &analysis.program, source)
        .map_err(|error| format!("{path}: cannot generate header: {error}"))
}

use morrow_cli::Analysis;

/// `morrow doc`: render the public API and its documentation, or emit the
/// machine-readable `.mh` header for tools and the future LSP.
pub fn command_doc(arguments: &[String]) -> ExitCode {
    let mut json = false;
    let mut header_path = None;
    let mut file = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--json" => json = true,
            "--from-header" => match option_value(arguments, &mut index, "--from-header") {
                Ok(value) => header_path = Some(PathBuf::from(value)),
                Err(error) => return usage("doc", error),
            },
            other if other.starts_with('-') => {
                return usage("doc", format!("unknown option `{other}`"))
            }
            value => {
                if file.is_some() {
                    return usage("doc", "pass one source file");
                }
                file = Some(value.to_string());
            }
        }
        index += 1;
    }
    if let Some(header_path) = header_path {
        let header = match read_header(&header_path) {
            Ok(header) => header,
            Err(error) => return fail("doc", error),
        };
        if json {
            match header.to_json_pretty() {
                Ok(text) => println!("{text}"),
                Err(error) => return fail("doc", error),
            }
        } else {
            print!("{}", header.to_markdown());
        }
        return ExitCode::SUCCESS;
    }
    let path = match resolve_main_path(file.as_deref()) {
        Ok(path) => path,
        Err(error) => return usage("doc", error),
    };
    let source = match read_source(&path) {
        Ok(source) => source,
        Err(error) => return usage("doc", error),
    };
    let analysis = analyze_library(&source);
    if analysis.has_errors() {
        eprint!("{}", analysis.render(&path, &source));
        return ExitCode::from(1);
    }
    let package = manifest_for_source(Path::new(&path))
        .map(|manifest| manifest.package)
        .unwrap_or_else(|| PackageInfo {
            name: Path::new(&path)
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "module".into()),
            version: "0.0.0".into(),
            kind: ProjectType::Library,
            edition: None,
            description: None,
            license: None,
        });
    let header = match header_for_source(&path, &source, &analysis, package) {
        Ok(header) => header,
        Err(error) => return fail("doc", error),
    };
    for warning in validate_docs(&header) {
        eprintln!("warning[D001]: {}: {}", warning.item, warning.message);
    }
    if json {
        match header.to_json_pretty() {
            Ok(text) => println!("{text}"),
            Err(error) => return fail("doc", error),
        }
    } else {
        print!("{}", header.to_markdown());
    }
    ExitCode::SUCCESS
}

/// `morrow update`: refresh versions of dependencies that name a registry.
pub fn command_update(arguments: &[String]) -> ExitCode {
    let mut registry = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--registry" => match option_value(arguments, &mut index, "--registry") {
                Ok(value) => registry = Some(PathBuf::from(value)),
                Err(error) => return usage("update", error),
            },
            other => return usage("update", format!("unknown option `{other}`")),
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
    let mut changed = 0;
    for (name, spec) in manifest.dependencies.clone() {
        let Some(registry_path) = spec
            .registry
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| registry.clone())
            .or_else(|| std::env::var_os("MORROW_REGISTRY").map(PathBuf::from))
        else {
            continue;
        };
        // `update` asks for the newest available version, ignoring the
        // current requirement; the resolved version is written back as `^x.y.z`.
        let found = match find_registry_package(&registry_path, &name, None) {
            Ok(found) => found,
            Err(error) => return fail("update", error),
        };
        let reader = match PackageReader::open(&found) {
            Ok(reader) => reader,
            Err(error) => return fail("update", error),
        };
        let mut updated = spec;
        updated.version = Some(format!("^{}", reader.package_info().version));
        if let Err(error) = manifest.set_dependency(&name, updated, false) {
            return fail("update", error);
        }
        println!("updated `{name}` to {}", reader.package_info().version);
        changed += 1;
    }
    if changed == 0 {
        println!("no registry dependencies to update");
        return ExitCode::SUCCESS;
    }
    if let Err(error) = std::fs::write(
        manifest_path(&root),
        manifest.to_toml_string().unwrap_or_default(),
    ) {
        return fail("update", format!("cannot write manifest: {error}"));
    }
    let installed = command_install(&[]);
    if installed != ExitCode::SUCCESS {
        return installed;
    }
    ExitCode::SUCCESS
}
