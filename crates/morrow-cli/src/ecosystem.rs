//! Package, dependency, registry and plugin commands for the Morrow CLI.
//!
//! The network registry is not implemented in this client. Local path
//! dependencies, a local registry directory (`MORROW_REGISTRY`) and local
//! publishing are real; commands that need a hosted registry fail clearly.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use morrow_cli::{
    analyze_with_leniency, bytecode_image, collect_assets, read_source, resolve_main_path,
};
use morrow_package::{
    generate_header, import_name, validate_docs, DependencyRepresentation, DependencySpec,
    PackageBuilder, PackageInfo, PackageManifest, PackageReader, ProjectType, MANIFEST_FILE,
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

pub(crate) fn project_root(argument: Option<&str>) -> Result<PathBuf, String> {
    let root = PathBuf::from(argument.unwrap_or("."));
    if !root.is_dir() {
        return Err(format!("`{}` is not a directory", root.display()));
    }
    Ok(root)
}

pub(crate) fn manifest_path(root: &Path) -> PathBuf {
    root.join(MANIFEST_FILE)
}

pub(crate) fn load_manifest(root: &Path) -> Result<PackageManifest, String> {
    PackageManifest::load(&manifest_path(root))
        .map_err(|error| format!("cannot load `{}`: {error}", manifest_path(root).display()))
}

pub(crate) fn source_path(root: &Path, kind: ProjectType) -> Option<PathBuf> {
    let candidates: &[&str] = match kind {
        ProjectType::Application => &["src/main.morrow", "main.morrow"],
        // A native-library may also ship pure Morrow helpers next to its C
        // headers and platform libraries. Toolchain packages carry their files
        // verbatim instead.
        ProjectType::Library | ProjectType::NativeLibrary => {
            &["src/lib.morrow", "src/main.morrow", "lib.morrow"]
        }
        ProjectType::Toolchain => &[],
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
pub(crate) fn build_project_package(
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

    let source_path = match manifest.package.kind {
        ProjectType::Application | ProjectType::Library => {
            Some(source_path(root, manifest.package.kind).ok_or_else(|| {
                format!(
                    "{} project needs `src/main.morrow` or `src/lib.morrow`",
                    manifest.package.kind
                )
            })?)
        }
        // A native-library package may be native-only (no Morrow source), or it
        // may carry pure Morrow helpers compiled into `bytecode/lib.mbc`.
        ProjectType::NativeLibrary => source_path(root, manifest.package.kind),
        ProjectType::Toolchain => None,
    };
    let mut bytecode_entry: Option<&str> = None;
    if let Some(source_path) = source_path {
        let source_name = source_path.display().to_string();
        let source = read_source(&source_name)?;
        let syntax_config = manifest
            .syntax_config()
            .map_err(|error| format!("invalid `[syntax]` configuration: {error}"))?;
        let require_main = manifest.package.kind == ProjectType::Application;
        let pure_analysis = analyze_with_leniency(&source, require_main, syntax_config.clone());
        if pure_analysis.has_errors() {
            return Err(pure_analysis.render(&source_name, &source));
        }
        let header = generate_header(&manifest, &pure_analysis.program, &source)
            .map_err(|error| format!("cannot generate Morrow header: {error}"))?;
        for warning in validate_docs(&header) {
            eprintln!("warning[D001]: {}: {}", warning.item, warning.message);
        }
        // Native-library helpers share a module with generated stubs for the
        // C binding declarations, so the packaged bytecode can call native
        // functions through FFI while keeping pure Morrow helpers executable.
        let (runtime_source, analysis) = if manifest.package.kind == ProjectType::NativeLibrary {
            let combined = morrow_package::combine_native_source(&source, &root.join("headers"))
                .map_err(|error| error.to_string())?;
            let combined_analysis = analyze_with_leniency(&combined, require_main, syntax_config);
            // The pure source was checked above. Generated C declarations
            // can include constructs the checker parses but rejects, such
            // as variadic native functions; the runtime FFI reports those
            // at call time, just like directory dependencies do.
            (combined, combined_analysis)
        } else {
            (source.clone(), pure_analysis)
        };
        let resource_dirs = ["resources", "assets"]
            .into_iter()
            .map(|name| root.join(name))
            .filter(|path| path.is_dir())
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>();
        let assets = collect_assets(&[], &resource_dirs)?;
        let image = bytecode_image(
            &source_name,
            runtime_source.len(),
            &analysis.program,
            &analysis.types,
            &analysis.conversions,
            assets,
        )?;
        let bytecode_name = if manifest.package.kind == ProjectType::Application {
            "bytecode/main.mbc"
        } else {
            "bytecode/lib.mbc"
        };
        builder.add_bytes(bytecode_name, image);
        bytecode_entry = Some(bytecode_name);
        // Native-library headers are named by their import name (for example
        // `headers/raylib.mh`) so they match the checked-in binding header.
        // Existing project files added below overwrite generated copies when
        // present.
        let header_name = if manifest.package.kind == ProjectType::NativeLibrary {
            import_name(&manifest.package.name)
        } else {
            manifest.package.name.clone()
        };
        builder.add_bytes(
            format!("headers/{header_name}.mh"),
            header
                .to_json_pretty()
                .map_err(|error| format!("cannot encode header: {error}"))?
                .into_bytes(),
        );
        builder.add_bytes(
            format!("docs/{header_name}.md"),
            header.to_markdown().into_bytes(),
        );
    }

    for directory in ["resources", "assets", "docs", "native", "headers", "bin"] {
        let path = root.join(directory);
        if path.is_dir() {
            add_tree(&mut builder, root, &path, directory)?;
        }
    }
    if manifest.package.kind == ProjectType::Toolchain {
        // A toolchain package carries its manifest, Morrow component sources
        // and any SDK or helper files next to them.
        add_tree(&mut builder, root, root, "")?;
    }
    for file in [
        "README.md",
        "LICENSE",
        "LICENSE.md",
        "plugin.toml",
        "toolchain.toml",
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

    let bytecode_metadata = bytecode_entry
        .map(|entry| format!("bytecode = \"{entry}\"\n"))
        .unwrap_or_default();
    let metadata = format!(
        "format = \"mpk-{}.{}\"\ntool = \"morrow {}\"\nname = \"{}\"\nversion = \"{}\"\nkind = \"{}\"\n{bytecode_metadata}",
        morrow_package::FORMAT_MAJOR,
        morrow_package::FORMAT_MINOR,
        env!("CARGO_PKG_VERSION"),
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
            let child_prefix = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            add_tree(builder, root, &path, &child_prefix)?;
        } else if metadata.is_file() {
            if name.ends_with(".mpk") {
                continue;
            }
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

pub(crate) fn resolve_dependency(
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
            reader
                .validate()
                .map_err(|error| format!("dependency `{name}` failed verification: {error}"))?;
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
    let resolved = crate::registry::resolve_remote_dependency(root, name, spec, None, None, false)?;
    Ok((resolved.bytes, resolved.manifest))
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
    let syntax_config = manifest_for_source(Path::new(&path))
        .and_then(|manifest| manifest.syntax_config().ok())
        .unwrap_or_default();
    let analysis = analyze_with_leniency(&source, false, syntax_config);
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
            authors: Vec::new(),
            keywords: Vec::new(),
            categories: Vec::new(),
            homepage: None,
            repository: None,
            documentation: None,
            private: false,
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
