//! Load importable library modules for `use` from project dependencies.
//!
//! Path dependencies are read from their directory. Registry and git
//! dependencies are read from the project cache (`.morrow/packages`) or the
//! shared cache; if neither has the package, the registry client downloads it
//! once and writes it to the project cache. The package surface (`.morrow`,
//! `.mh` or C headers) becomes a `ModuleApi` for the checker and a
//! `RuntimeModule` for the interpreter.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use morrow_interpreter::RuntimeModule;
use morrow_package::{
    cache_stem, import_name, surface_from_directory, surface_from_package, DependencySpec,
    PackageId, PackageReader, PackageSurface,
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
}

struct RuntimeSource {
    program: Program,
    types: HashMap<usize, Ty>,
    conversions: HashMap<(usize, usize), Ty>,
}

enum Dependency {
    Directory(PackageSurface),
    Package {
        surface: PackageSurface,
        canonical: Option<String>,
        bytecode: Option<RuntimeSource>,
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
        let (surface, canonical, bytecode) = match dependency {
            Dependency::Directory(surface) => (surface, None, None),
            Dependency::Package {
                surface,
                canonical,
                bytecode,
            } => (surface, canonical, bytecode),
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
            return Ok(Dependency::Directory(surface));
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
    })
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
