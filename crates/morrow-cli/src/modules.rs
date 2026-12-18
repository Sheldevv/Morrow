//! Load importable library modules for `use` from project dependencies.
//!
//! Path dependencies are read from their directory. Registry and git
//! dependencies are read from the project cache (`.morrow/packages`) or the
//! shared cache; if neither has the package, the registry client downloads it
//! once and writes it to the project cache. The package surface (`.morrow`,
//! `.mh` or C headers) becomes a `ModuleApi` for the checker and a
//! `RuntimeModule` for the interpreter.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use morrow_interpreter::RuntimeModule;
use morrow_package::{
    cache_stem, import_name, surface_from_directory, surface_from_package, DependencySpec,
    PackageId, PackageManifest, PackageReader, PackageSurface, ProjectType,
};
use morrow_semantics::{ModuleApi, ProjectSources, Ty};
use morrow_syntax::{parse_program, ItemKind, OopMode, Program};

#[derive(Default)]
pub struct LoadedModules {
    pub apis: Vec<ModuleApi>,
    pub runtime: Vec<RuntimeModule>,
    pub warnings: Vec<String>,
    pub project: Option<ProjectSources>,
    pub mode: OopMode,
    pub root: Option<PathBuf>,
    /// C headers and native libraries carried by native-library dependencies.
    pub native: Vec<NativeDependency>,
}

pub struct NativeDependency {
    pub names: Vec<String>,
    /// Host-selected headers and libraries. `Some` marks a C-library dependency.
    pub library: Option<morrow_native::NativeLibrary>,
    /// Packaged native libraries keyed by `native/<platform>/` directory name.
    pub platforms: BTreeMap<String, morrow_native::NativeLibrary>,
}

impl LoadedModules {
    /// True when the program imports a dependency that carries a C library.
    pub fn program_uses_native_library(&self, program: &Program) -> bool {
        let imports_native = |spelling: &str| {
            self.native
                .iter()
                .any(|dep| dep.library.is_some() && dep.names.iter().any(|name| name == spelling))
        };
        program.items.iter().any(|item| {
            let ItemKind::Use(declaration) = &item.kind else {
                return false;
            };
            declaration
                .path
                .first()
                .is_some_and(|name| imports_native(name))
                || declaration
                    .items
                    .iter()
                    .any(|entry| entry.path.first().is_some_and(|name| imports_native(name)))
        })
    }

    /// Native modules and the C libraries they link for one native target.
    ///
    /// Each packaged dependency contributes the library from its matching
    /// `native/<platform>/` directory. A dependency that carries libraries for
    /// other platforms but none for `target` returns an actionable error.
    pub fn native_modules_for_target(
        &self,
        target: &morrow_native::Target,
    ) -> Result<
        (
            Vec<morrow_native::NativeModule>,
            Vec<morrow_native::NativeLibrary>,
        ),
        String,
    > {
        let platform_dirs = native_platform_dirs_for_target(target);
        let mut libraries = Vec::new();
        let mut dep_library = Vec::new();
        for dep in &self.native {
            match &dep.library {
                Some(library) => {
                    let selected = if dep.platforms.is_empty() {
                        library.clone()
                    } else {
                        match platform_dirs
                            .iter()
                            .find_map(|platform| dep.platforms.get(platform))
                        {
                            Some(selected) => selected.clone(),
                            None => {
                                let name = dep
                                    .names
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "native library".to_string());
                                let checked = platform_dirs
                                    .iter()
                                    .map(|platform| format!("native/{platform}/"))
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                return Err(format!(
                                    "packaged C library `{name}` has no native libraries for target `{}` (checked {checked}); add target libraries under native/<platform>/ or build with a matching packaged library",
                                    target.name
                                ));
                            }
                        }
                    };
                    dep_library.push(Some(libraries.len()));
                    libraries.push(selected);
                }
                None => dep_library.push(None),
            }
        }
        let mut modules = Vec::new();
        for runtime in &self.runtime {
            let dependency = self
                .native
                .iter()
                .position(|dep| runtime.names.iter().any(|name| dep.names.contains(name)));
            let library = dependency.and_then(|index| dep_library[index]);
            let project = dependency.is_none();
            if project
                && runtime.program.items.iter().any(|item| {
                    matches!(&item.kind, ItemKind::Function(function) if function.name == "main")
                })
            {
                continue;
            }
            modules.push(morrow_native::NativeModule {
                names: runtime.names.clone(),
                program: runtime.program.clone(),
                types: runtime.types.clone(),
                library,
                project,
            });
        }
        Ok((modules, libraries))
    }

    /// Imported modules in the form the bytecode image embeds.
    pub fn bytecode_modules(&self) -> Vec<morrow_bytecode::BytecodeModule> {
        self.runtime
            .iter()
            .map(|module| {
                morrow_bytecode::BytecodeModule::new(
                    module.names.clone(),
                    module.program.clone(),
                    module.types.clone(),
                    module.conversions.clone(),
                )
            })
            .collect()
    }
}

struct RuntimeSource {
    program: Program,
    types: HashMap<usize, Ty>,
    conversions: HashMap<(usize, usize), Ty>,
}

type NativeCollection = (
    Option<morrow_native::NativeLibrary>,
    BTreeMap<String, morrow_native::NativeLibrary>,
);

enum Dependency {
    Directory {
        surface: PackageSurface,
        native: Option<NativeCollection>,
    },
    Package {
        surface: PackageSurface,
        canonical: Option<String>,
        bytecode: Option<RuntimeSource>,
        native: Option<NativeCollection>,
    },
}

pub fn load_project_modules(path: &str, source: &str) -> LoadedModules {
    let mut loaded = LoadedModules::default();
    let Some(root) = crate::toolchain::project_for_path(Path::new(path)) else {
        return loaded;
    };
    if !crate::ecosystem::manifest_path(&root).is_file() {
        return loaded;
    }
    let manifest = match crate::ecosystem::load_manifest(&root) {
        Ok(manifest) => manifest,
        Err(error) => {
            loaded.warnings.push(error);
            return loaded;
        }
    };
    let mode = match manifest.oop_mode() {
        Ok(mode) => mode,
        Err(error) => {
            loaded
                .warnings
                .push(format!("invalid `[language] oop_mode`: {error}"));
            OopMode::default()
        }
    };
    loaded.mode = mode;
    loaded.root = Some(root.clone());
    let uses = collect_uses(source);
    for (name, spec) in &manifest.dependencies {
        let dependency = match load_dependency(&root, name, spec) {
            Ok(dependency) => dependency,
            Err(error) => {
                loaded
                    .warnings
                    .push(format!("dependency `{name}`: {error}"));
                continue;
            }
        };
        let (surface, canonical, bytecode, native, native_platforms) = match dependency {
            Dependency::Directory { surface, native } => {
                let (library, platforms) = native.unwrap_or_default();
                (surface, None, None, library, platforms)
            }
            Dependency::Package {
                surface,
                canonical,
                bytecode,
                native,
            } => {
                let (library, platforms) = native.unwrap_or_default();
                (surface, canonical, bytecode, library, platforms)
            }
        };
        let primary = surface.name.clone();
        if primary.is_empty() {
            continue;
        }
        let mut names: Vec<String> = Vec::new();
        let push_name = |value: String, names: &mut Vec<String>| {
            if !value.is_empty() && !names.contains(&value) {
                names.push(value);
            }
        };
        push_name(primary.clone(), &mut names);
        push_name(name.clone(), &mut names);
        push_name(import_name(name), &mut names);
        if let Some(canonical) = &canonical {
            push_name(import_name(canonical), &mut names);
        }
        for (import, alias) in &uses {
            let matches_module = names.iter().any(|candidate| candidate == import);
            if !matches_module {
                continue;
            }
            match alias {
                Some(alias) => push_name(alias.clone(), &mut names),
                None => push_name(import.clone(), &mut names),
            }
        }
        let Some(mut api) = morrow_semantics::module_api(&primary, &surface.source) else {
            loaded.warnings.push(format!(
                "dependency `{name}`: the header or library source has syntax errors"
            ));
            continue;
        };
        api.name = primary.clone();
        api.names = names
            .iter()
            .filter(|candidate| **candidate != primary)
            .cloned()
            .collect();
        api.is_dependency = true;
        let runtime_source = match bytecode {
            Some(bytecode) => bytecode,
            None => {
                let analysis = morrow_cli::analyze_with_modules(
                    &surface.source,
                    false,
                    morrow_syntax::LeniencyConfig::default(),
                    &loaded.apis,
                );
                RuntimeSource {
                    program: analysis.program,
                    types: analysis.types,
                    conversions: analysis.conversions,
                }
            }
        };
        loaded.native.push(NativeDependency {
            names: names.clone(),
            library: native,
            platforms: native_platforms,
        });
        loaded.runtime.push(RuntimeModule {
            names,
            program: runtime_source.program,
            types: runtime_source.types,
            conversions: runtime_source.conversions,
        });
        loaded.apis.push(api);
    }
    let sources = morrow_semantics::build_project_sources(&root, mode, &loaded.apis);
    for (file, diagnostic) in &sources.diagnostics {
        if !diagnostic.is_error() {
            loaded
                .warnings
                .push(format!("{file}: {}", diagnostic.message));
        }
    }
    let dependency_runtime: Vec<usize> = (0..loaded.apis.len()).collect();
    let mut api_runtime: Vec<Vec<usize>> = vec![Vec::new(); sources.modules.len()];
    for (api_index, runtime_index) in dependency_runtime.into_iter().enumerate() {
        if runtime_index < loaded.runtime.len() {
            api_runtime[api_index].push(runtime_index);
        }
    }
    let mut pending_aliases: Vec<(String, Vec<usize>)> = Vec::new();
    for file in &sources.files {
        let check_config = sources.config_for_file(file);
        let analysis = morrow_cli::analyze_with_check_config(
            &file.source,
            false,
            morrow_syntax::LeniencyConfig::default(),
            &sources.modules,
            check_config,
        );
        let mut names = vec![file.module_name.clone()];
        if let Some(package) = &file.effective_package {
            if !names.contains(package) {
                names.push(package.clone());
            }
        }
        let runtime_index = loaded.runtime.len();
        loaded.runtime.push(RuntimeModule {
            names,
            program: analysis.program,
            types: analysis.types,
            conversions: analysis.conversions,
        });
        api_runtime[file.file_api_index].push(runtime_index);
        if let Some(package_index) = file.package_api_index {
            api_runtime[package_index].push(runtime_index);
        }
        for (alias, indices) in &analysis.resolved_imports.aliases {
            pending_aliases.push((alias.clone(), indices.clone()));
        }
    }
    for (alias, indices) in pending_aliases {
        for api_index in indices {
            if let Some(runtime_indices) = api_runtime.get(api_index) {
                for runtime_index in runtime_indices {
                    if let Some(module) = loaded.runtime.get_mut(*runtime_index) {
                        if !module.names.contains(&alias) {
                            module.names.push(alias.clone());
                        }
                    }
                }
            }
        }
    }
    loaded.apis = sources.modules.clone();
    loaded.project = Some(sources);
    loaded
}

fn collect_uses(source: &str) -> Vec<(String, Option<String>)> {
    let parsed = parse_program(source);
    parsed
        .program
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ItemKind::Use(declaration) => declaration
                .path
                .first()
                .cloned()
                .map(|first| (first, declaration.alias.clone())),
            _ => None,
        })
        .collect()
}

fn load_dependency(root: &Path, name: &str, spec: &DependencySpec) -> Result<Dependency, String> {
    if let Some(path) = &spec.path {
        let path = if path.is_absolute() {
            path.clone()
        } else {
            root.join(path)
        };
        if path.is_dir() {
            let surface = surface_from_directory(&path).map_err(|error| error.to_string())?;
            let native = match PackageManifest::load(&path) {
                Ok(manifest) if manifest.package.kind == ProjectType::NativeLibrary => {
                    collect_directory_native(&path)
                }
                _ => None,
            };
            return Ok(Dependency::Directory { surface, native });
        }
        if path.is_file() {
            let reader = PackageReader::open(&path).map_err(|error| error.to_string())?;
            reader.validate().map_err(|error| error.to_string())?;
            return package_dependency(reader);
        }
        return Err(format!(
            "path `{}` is neither a package nor a directory",
            path.display()
        ));
    }
    if let Some(reader) = cached_reader(root, name, spec.version.as_deref()) {
        return package_dependency(reader);
    }
    let resolved = crate::registry::resolve_remote_dependency(root, name, spec, None, None, false)?;
    let reader = PackageReader::from_bytes(resolved.bytes.clone())
        .map_err(|error| format!("downloaded package is invalid: {error}"))?;
    reader
        .validate()
        .map_err(|error| format!("downloaded package failed verification: {error}"))?;
    let cache = root.join(".morrow/packages");
    if std::fs::create_dir_all(&cache).is_ok() {
        let _ = std::fs::write(
            cache.join(format!(
                "{}.mpk",
                cache_stem(&resolved.manifest.package.name)
            )),
            &resolved.bytes,
        );
        let _ = std::fs::write(
            cache.join(format!("{}.mpk", cache_stem(name))),
            &resolved.bytes,
        );
    }
    package_dependency(reader)
}

fn package_dependency(reader: PackageReader) -> Result<Dependency, String> {
    let canonical = Some(reader.manifest().package.name.clone());
    let native = if reader.project_type() == ProjectType::NativeLibrary {
        collect_package_native(&reader)
    } else {
        None
    };
    let surface = surface_from_package(&reader).map_err(|error| error.to_string())?;
    let bytecode = reader
        .read_bytecode("bytecode/lib.mbc")
        .ok()
        .map(|module| RuntimeSource {
            program: module.program,
            types: module
                .types
                .into_iter()
                .map(|(key, ty)| (key as usize, ty))
                .collect(),
            conversions: module
                .conversions
                .into_iter()
                .map(|((start, end), ty)| ((start as usize, end as usize), ty))
                .collect(),
        });
    Ok(Dependency::Package {
        surface,
        canonical,
        bytecode,
        native,
    })
}

fn native_platform_dirs_for_target(target: &morrow_native::Target) -> Vec<String> {
    let architecture = match target.architecture {
        "x86" | "i686" => "x86",
        other => other,
    };
    match target.os {
        "windows" => vec![
            format!("windows-{architecture}-mingw"),
            format!("windows-{architecture}"),
        ],
        "macos" => vec![format!("macos-{architecture}")],
        other => vec![format!("{other}-{architecture}")],
    }
}

fn native_platform_dirs() -> Vec<String> {
    native_platform_dirs_for_target(&morrow_native::host_target())
}

#[derive(Clone, Default)]
struct PlatformBundle {
    libraries: Vec<(String, Vec<u8>)>,
    dynamic: bool,
    fallback: Option<(Vec<(String, Vec<u8>)>, bool)>,
}

fn build_native_library(
    headers: Vec<(String, Vec<u8>)>,
    bundle: PlatformBundle,
) -> morrow_native::NativeLibrary {
    let fallback = bundle.fallback.map(|(libraries, dynamic)| {
        Box::new(morrow_native::NativeLibrary {
            headers: headers.clone(),
            libraries,
            dynamic,
            fallback: None,
        })
    });
    morrow_native::NativeLibrary {
        headers,
        libraries: bundle.libraries,
        dynamic: bundle.dynamic,
        fallback,
    }
}

fn finish_native_collection(
    headers: Vec<(String, Vec<u8>)>,
    platform_libs: BTreeMap<String, PlatformBundle>,
) -> Option<NativeCollection> {
    if headers.is_empty() && platform_libs.is_empty() {
        return None;
    }
    let host_platform = native_platform_dirs()
        .into_iter()
        .find(|platform| platform_libs.contains_key(platform));
    let host_bundle = host_platform
        .and_then(|platform| platform_libs.get(&platform).cloned())
        .unwrap_or_default();
    let library = build_native_library(headers.clone(), host_bundle);
    let platforms = platform_libs
        .into_iter()
        .map(|(platform, bundle)| (platform, build_native_library(headers.clone(), bundle)))
        .collect();
    Some((Some(library), platforms))
}

fn is_dynamic_library_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".dll") || lower.ends_with(".dylib") || lower.contains(".so")
}

fn pick_library<'a>(candidates: &'a [(String, String)]) -> Option<(&'a str, &'a str, bool)> {
    let static_lib = candidates.iter().find(|(name, _)| {
        let lower = name.to_lowercase();
        !lower.contains("dll") && (lower.ends_with(".a") || lower.ends_with(".lib"))
    });
    if let Some((name, path)) = static_lib {
        return Some((name, path, false));
    }
    candidates
        .iter()
        .find(|(name, _)| is_dynamic_library_name(name))
        .map(|(name, path)| (name.as_str(), path.as_str(), true))
}

fn platform_bundle_from_candidates(
    candidates: &[(String, String)],
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<PlatformBundle> {
    let (name, path, is_dynamic) = pick_library(candidates)?;
    let bytes = read(path)?;
    let mut bundle = PlatformBundle {
        libraries: vec![(name.to_string(), bytes)],
        dynamic: is_dynamic,
        fallback: None,
    };
    if !is_dynamic {
        if let Some((fallback_name, fallback_path)) = candidates
            .iter()
            .find(|(name, _)| is_dynamic_library_name(name))
        {
            if let Some(fallback_bytes) = read(fallback_path) {
                bundle.fallback = Some((vec![(fallback_name.clone(), fallback_bytes)], true));
            }
        }
    }
    Some(bundle)
}

fn collect_directory_native(directory: &Path) -> Option<NativeCollection> {
    let header_dir = directory.join("headers");
    let mut headers = Vec::new();
    if header_dir.is_dir() {
        collect_header_files(&header_dir, &header_dir, &mut headers);
        headers.sort_by(|left, right| left.0.cmp(&right.0));
    }
    let mut platform_names: Vec<String> = std::fs::read_dir(directory.join("native"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    platform_names.sort();
    let mut platform_libs = BTreeMap::new();
    for platform in platform_names {
        let dir = directory.join("native").join(&platform);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<(String, PathBuf)> = entries
            .flatten()
            .map(|entry| {
                (
                    entry.file_name().to_string_lossy().to_string(),
                    entry.path(),
                )
            })
            .filter(|(_, path)| path.is_file())
            .collect();
        files.sort_by(|left, right| left.0.cmp(&right.0));
        let candidates: Vec<(String, String)> = files
            .iter()
            .map(|(name, path)| (name.clone(), path.display().to_string()))
            .collect();
        if let Some(bundle) =
            platform_bundle_from_candidates(&candidates, |path| std::fs::read(path).ok())
        {
            platform_libs.insert(platform, bundle);
        }
    }
    finish_native_collection(headers, platform_libs)
}

fn collect_header_files(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_header_files(root, &path, out);
        } else if path.extension().and_then(|value| value.to_str()) == Some("h") {
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(relative) = path.strip_prefix(root) {
                    let name = relative.to_string_lossy().replace('\\', "/");
                    out.push((name, bytes));
                }
            }
        }
    }
}

fn collect_package_native(reader: &PackageReader) -> Option<NativeCollection> {
    let mut paths = reader.entry_paths();
    paths.sort();
    let mut headers = Vec::new();
    for path in &paths {
        if let Some(relative) = path.strip_prefix("headers/") {
            if relative.ends_with(".h") {
                if let Ok(bytes) = reader.read(path) {
                    headers.push((relative.to_string(), bytes));
                }
            }
        }
    }
    let mut platform_candidates: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for path in &paths {
        let Some(rest) = path.strip_prefix("native/") else {
            continue;
        };
        let mut parts = rest.splitn(2, '/');
        let Some(platform) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        if file.is_empty() || file.contains('/') {
            continue;
        }
        platform_candidates
            .entry(platform.to_string())
            .or_default()
            .push((file.to_string(), path.clone()));
    }
    let mut platform_libs = BTreeMap::new();
    for (platform, mut candidates) in platform_candidates {
        candidates.sort_by(|left, right| left.0.cmp(&right.0));
        if let Some(bundle) =
            platform_bundle_from_candidates(&candidates, |path| reader.read(path).ok())
        {
            platform_libs.insert(platform, bundle);
        }
    }
    finish_native_collection(headers, platform_libs)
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

fn cached_reader(root: &Path, name: &str, version: Option<&str>) -> Option<PackageReader> {
    let candidates = candidate_names(name);
    let project = root.join(".morrow/packages");
    for candidate in &candidates {
        let path = project.join(format!("{}.mpk", cache_stem(candidate)));
        if let Ok(reader) = PackageReader::open(&path) {
            return Some(reader);
        }
    }
    let global = crate::registry::cache_root().join("packages");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&global)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("mpk"))
        .collect();
    files.sort();
    for candidate in &candidates {
        let stem = cache_stem(candidate);
        if let Some(version) = version {
            if !version.starts_with('^') && !version.starts_with('~') && !version.contains('*') {
                let path = global.join(format!("{stem}-{version}.mpk"));
                if let Ok(reader) = PackageReader::open(&path) {
                    return Some(reader);
                }
            }
        }
        let prefix = format!("{stem}-");
        if let Some(path) = files.iter().rev().find(|path| {
            path.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|file| file.starts_with(&prefix) && file.ends_with(".mpk"))
        }) {
            if let Ok(reader) = PackageReader::open(path) {
                return Some(reader);
            }
        }
    }
    None
}
