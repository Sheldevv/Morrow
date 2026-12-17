//! Shared project source discovery and module construction.
//!
//! The CLI and the LSP both call this module so project-wide discovery, file
//! module paths, logical packages and `pub`/`pub(package)` visibility follow
//! exactly one implementation.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use morrow_diagnostics::Diagnostic;
use morrow_syntax::{parse_program, ItemKind, OopMode, Program};

use crate::check::{project_file_api, CheckConfig};
use crate::module::ModuleApi;

#[derive(Clone)]
pub struct ProjectFile {
    pub absolute_path: PathBuf,
    pub relative_path: String,
    pub module_path: Vec<String>,
    pub module_name: String,
    pub explicit_package: Option<String>,
    /// Package used for package imports in Project/Hybrid; the file module path
    /// for files without a `package` declaration; empty in File mode.
    pub effective_package: Option<String>,
    pub source: String,
    pub program: Program,
    pub parse_diagnostics: Vec<Diagnostic>,
    pub file_api_index: usize,
    pub package_api_index: Option<usize>,
}

#[derive(Clone, Default)]
pub struct ProjectSources {
    pub root: PathBuf,
    pub mode: OopMode,
    pub files: Vec<ProjectFile>,
    pub modules: Vec<ModuleApi>,
    pub dependency_count: usize,
    pub diagnostics: Vec<(String, Diagnostic)>,
}

impl ProjectSources {
    pub fn config_for_file(&self, file: &ProjectFile) -> CheckConfig {
        CheckConfig {
            oop_mode: self.mode,
            current_file: Some(file.relative_path.clone()),
            current_package: if self.mode.allows_packages() {
                file.explicit_package.clone()
            } else {
                None
            },
        }
    }

    pub fn file_by_path(&self, path: &Path) -> Option<&ProjectFile> {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.files
            .iter()
            .find(|file| file.absolute_path == canonical)
            .or_else(|| {
                let text = normalize_slashes(&path.to_string_lossy());
                self.files.iter().find(|file| {
                    file.relative_path.ends_with(&text) || text.ends_with(&file.relative_path)
                })
            })
    }

    pub fn config_for_path(&self, path: &Path) -> CheckConfig {
        if let Some(file) = self.file_by_path(path) {
            return self.config_for_file(file);
        }
        let (relative, _) = file_module_path(&self.root, path);
        CheckConfig {
            oop_mode: self.mode,
            current_file: Some(relative),
            current_package: None,
        }
    }
}

fn normalize_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

/// Return `(relative_path, module_path)` for a source file under `root`.
/// Paths below `src/` are stripped for the module path. The relative path keeps
/// the `src/` prefix, e.g. `src/entities/player.morrow`.
pub fn file_module_path(root: &Path, path: &Path) -> (String, Vec<String>) {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let relative = path
        .strip_prefix(&root)
        .map(|value| normalize_slashes(&value.to_string_lossy()))
        .unwrap_or_else(|_| {
            normalize_slashes(
                &path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default(),
            )
        });
    let module_relative = relative.strip_prefix("src/").unwrap_or(&relative);
    let without_extension = module_relative
        .strip_suffix(".morrow")
        .unwrap_or(module_relative);
    let segments: Vec<String> = without_extension
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_string)
        .collect();
    let module_path = if segments.is_empty() {
        path.file_stem()
            .map(|stem| vec![stem.to_string_lossy().to_string()])
            .unwrap_or_else(|| vec!["main".to_string()])
    } else {
        segments
    };
    (relative, module_path)
}

pub fn check_config_for(
    root: &Path,
    mode: OopMode,
    path: &Path,
    explicit_package: Option<String>,
) -> CheckConfig {
    let (relative, _) = file_module_path(root, path);
    CheckConfig {
        oop_mode: mode,
        current_file: Some(relative),
        current_package: if mode.allows_packages() {
            explicit_package
        } else {
            None
        },
    }
}

fn collect_source_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if name.starts_with('.') {
                continue;
            }
            let is_project_root = directory.join("src").is_dir();
            if is_project_root
                && matches!(
                    name,
                    "target" | "dist" | "examples" | "tests" | "node_modules"
                )
            {
                continue;
            }
            collect_source_files(&path, files);
        } else if path.extension().and_then(|value| value.to_str()) == Some("morrow") {
            files.push(path);
        }
    }
}

pub fn source_files(root: &Path) -> Vec<PathBuf> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let scan_root = if root.join("src").is_dir() {
        root.join("src")
    } else {
        root
    };
    let mut files = Vec::new();
    collect_source_files(&scan_root, &mut files);
    files.sort();
    files
}

fn merge_package_api(package: &str, file_apis: &[ModuleApi]) -> ModuleApi {
    let mut api = ModuleApi {
        name: package.to_string(),
        names: vec![package.to_string()],
        package: Some(package.to_string()),
        is_package: true,
        ..ModuleApi::default()
    };
    let mut type_owner: HashMap<String, usize> = HashMap::new();
    let mut value_owner: HashMap<String, usize> = HashMap::new();
    for (file_index, source) in file_apis.iter().enumerate() {
        api.package_items
            .extend(source.package_items.iter().cloned());
        for (name, info) in &source.structs {
            if let Some(owner) = type_owner.get(name).copied() {
                if owner != file_index {
                    api.ambiguous.insert(name.clone());
                }
                continue;
            }
            type_owner.insert(name.clone(), file_index);
            api.structs.insert(name.clone(), info.clone());
        }
        for (name, info) in &source.enums {
            if let Some(owner) = type_owner.get(name).copied() {
                if owner != file_index {
                    api.ambiguous.insert(name.clone());
                }
                continue;
            }
            type_owner.insert(name.clone(), file_index);
            api.enums.insert(name.clone(), info.clone());
        }
        for (name, ty) in &source.aliases {
            if let Some(owner) = type_owner.get(name).copied() {
                if owner != file_index {
                    api.ambiguous.insert(name.clone());
                }
                continue;
            }
            type_owner.insert(name.clone(), file_index);
            api.aliases.insert(name.clone(), ty.clone());
        }
        for (name, sig) in &source.functions {
            if let Some(owner) = value_owner.get(name).copied() {
                if owner != file_index {
                    api.ambiguous.insert(name.clone());
                }
                continue;
            }
            value_owner.insert(name.clone(), file_index);
            api.functions.insert(name.clone(), sig.clone());
        }
        for (name, ty) in &source.constants {
            if let Some(owner) = value_owner.get(name).copied() {
                if owner != file_index {
                    api.ambiguous.insert(name.clone());
                }
                continue;
            }
            value_owner.insert(name.clone(), file_index);
            api.constants.insert(name.clone(), ty.clone());
        }
        for (key, sig) in &source.methods {
            api.methods
                .entry(key.clone())
                .or_insert_with(|| sig.clone());
        }
    }
    api
}

/// Discover project source files, build file and package module APIs, and
/// return the combined module table (dependency modules first).
pub fn build_project_sources(
    root: &Path,
    mode: OopMode,
    dependency_apis: &[ModuleApi],
) -> ProjectSources {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut sources = ProjectSources {
        root: root.clone(),
        mode,
        modules: Vec::new(),
        dependency_count: dependency_apis.len(),
        ..ProjectSources::default()
    };
    for dependency in dependency_apis {
        let mut api = dependency.clone();
        api.is_dependency = true;
        api.is_package = false;
        sources.modules.push(api);
    }
    let mut files: Vec<ProjectFile> = Vec::new();
    for absolute_path in source_files(&root) {
        let Ok(source) = std::fs::read_to_string(&absolute_path) else {
            continue;
        };
        let parsed = parse_program(&source);
        let (relative_path, module_path) = file_module_path(&root, &absolute_path);
        let module_name = module_path.join(".");
        let explicit_package = if mode.allows_packages() {
            parsed
                .program
                .package
                .as_ref()
                .map(|package| package.path.join("."))
                .filter(|name| !name.is_empty())
        } else {
            None
        };
        let effective_package = if mode.allows_packages() {
            Some(
                explicit_package
                    .clone()
                    .unwrap_or_else(|| module_name.clone()),
            )
        } else {
            None
        };
        let file_api_index = sources.modules.len();
        let mut api = ModuleApi {
            name: module_name.clone(),
            names: vec![module_name.clone()],
            package: explicit_package.clone(),
            source_relative: Some(relative_path.clone()),
            source_path: Some(absolute_path.clone()),
            file_module_path: module_path.clone(),
            is_dependency: false,
            is_package: false,
            ..ModuleApi::default()
        };
        api.package = explicit_package.clone();
        sources.modules.push(api);
        files.push(ProjectFile {
            absolute_path,
            relative_path,
            module_path,
            module_name,
            explicit_package,
            effective_package,
            source,
            parse_diagnostics: parsed.diagnostics,
            program: parsed.program,
            file_api_index,
            package_api_index: None,
        });
    }
    // Create package module slots in deterministic package-name order.
    let mut package_groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    if mode.allows_packages() {
        for (file_index, file) in files.iter().enumerate() {
            if let Some(package) = &file.effective_package {
                package_groups
                    .entry(package.clone())
                    .or_default()
                    .push(file_index);
            }
        }
    }
    let mut package_indices: BTreeMap<String, usize> = BTreeMap::new();
    for (package, members) in &package_groups {
        let index = sources.modules.len();
        sources.modules.push(ModuleApi {
            name: package.clone(),
            names: vec![package.clone()],
            package: Some(package.clone()),
            is_package: true,
            ..ModuleApi::default()
        });
        package_indices.insert(package.clone(), index);
        for member in members {
            files[*member].package_api_index = Some(index);
        }
    }
    // Iteratively resolve APIs so cross-file and cross-package types settle.
    for _ in 0..3 {
        let snapshot = sources.modules.clone();
        for file_index in 0..files.len() {
            let file = &files[file_index];
            let config = CheckConfig {
                oop_mode: mode,
                current_file: Some(file.relative_path.clone()),
                current_package: if mode.allows_packages() {
                    file.explicit_package.clone()
                } else {
                    None
                },
            };
            let mut api = project_file_api(&file.module_name, &file.program, &snapshot, config);
            api.name = file.module_name.clone();
            api.names = vec![file.module_name.clone()];
            api.package = file.explicit_package.clone();
            api.source_relative = Some(file.relative_path.clone());
            api.source_path = Some(file.absolute_path.clone());
            api.file_module_path = file.module_path.clone();
            api.is_dependency = false;
            api.is_package = false;
            sources.modules[file.file_api_index] = api;
        }
        for (package, members) in &package_groups {
            let file_apis: Vec<ModuleApi> = members
                .iter()
                .map(|file_index| {
                    let file = &files[*file_index];
                    sources.modules[file.file_api_index].clone()
                })
                .collect();
            let merged = merge_package_api(package, &file_apis);
            if let Some(index) = package_indices.get(package) {
                sources.modules[*index] = merged;
            }
        }
    }
    sources.files = files;
    detect_package_cycles(&mut sources);
    sources
}

#[derive(Clone)]
struct PackageEdge {
    file_index: usize,
    from: String,
    to: String,
    span: morrow_diagnostics::Span,
}

fn import_target_modules(
    modules: &[ModuleApi],
    path: &[String],
    glob: bool,
    mode: OopMode,
) -> Vec<usize> {
    if path.is_empty() || path[0] == "std" || path[0] == "crate" {
        return Vec::new();
    }
    let mut prefix: Option<(usize, usize)> = None;
    for length in (1..=path.len()).rev() {
        let dotted = path[..length].join(".");
        if let Some(index) = modules
            .iter()
            .position(|module| module.is_dependency && module.matches_name(&dotted))
        {
            prefix = Some((index, length));
            break;
        }
        if mode.allows_packages() {
            if let Some(index) = modules.iter().position(|module| {
                module.is_package
                    && !module.is_dependency
                    && (module.package.as_deref() == Some(dotted.as_str())
                        || module.name == dotted
                        || module.matches_name(&dotted))
            }) {
                prefix = Some((index, length));
                break;
            }
        }
        if let Some(index) = modules.iter().position(|module| {
            !module.is_dependency
                && !module.is_package
                && module.file_module_path.join(".") == dotted
        }) {
            prefix = Some((index, length));
            break;
        }
    }
    if glob {
        if let Some((index, length)) = prefix {
            if length == path.len() {
                return vec![index];
            }
        }
        return modules
            .iter()
            .enumerate()
            .filter(|(_, module)| {
                !module.is_dependency
                    && !module.is_package
                    && module.file_module_path.len() == path.len() + 1
                    && module.file_module_path[..path.len()] == path[..]
            })
            .map(|(index, _)| index)
            .collect();
    }
    match prefix {
        Some((index, length)) if length == path.len() || length + 1 == path.len() => vec![index],
        _ => Vec::new(),
    }
}

fn module_package(modules: &[ModuleApi], files: &[ProjectFile], index: usize) -> Option<String> {
    let module = modules.get(index)?;
    if module.is_package {
        return module.package.clone().or_else(|| Some(module.name.clone()));
    }
    if module.is_dependency {
        return None;
    }
    files
        .iter()
        .find(|file| file.file_api_index == index)
        .and_then(|file| file.effective_package.clone())
}

fn path_back(
    adjacency: &BTreeMap<String, BTreeSet<String>>,
    start: &str,
    goal: &str,
) -> Option<Vec<String>> {
    if start == goal {
        return Some(vec![start.to_string()]);
    }
    let mut queue: Vec<Vec<String>> = vec![vec![start.to_string()]];
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(start.to_string());
    while !queue.is_empty() {
        let path = queue.remove(0);
        let last = path.last()?;
        if let Some(next) = adjacency.get(last) {
            for target in next {
                if seen.contains(target) {
                    continue;
                }
                let mut updated = path.clone();
                updated.push(target.clone());
                if target == goal {
                    return Some(updated);
                }
                seen.insert(target.clone());
                queue.push(updated);
            }
        }
    }
    None
}

/// Reject circular dependencies between distinct logical packages (spec M-1).
/// Cycles within one package remain legal because the compiler resolves the
/// whole package at once.
fn detect_package_cycles(sources: &mut ProjectSources) {
    if !sources.mode.allows_packages() {
        return;
    }
    let mut edges: Vec<PackageEdge> = Vec::new();
    let mut adjacency: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (file_index, file) in sources.files.iter().enumerate() {
        let Some(from) = file.effective_package.clone() else {
            continue;
        };
        for item in &file.program.items {
            let ItemKind::Use(declaration) = &item.kind else {
                continue;
            };
            for entry in &declaration.items {
                let targets =
                    import_target_modules(&sources.modules, &entry.path, entry.glob, sources.mode);
                for target_index in targets {
                    let Some(to) = module_package(&sources.modules, &sources.files, target_index)
                    else {
                        continue;
                    };
                    if to == from {
                        continue;
                    }
                    adjacency
                        .entry(from.clone())
                        .or_default()
                        .insert(to.clone());
                    edges.push(PackageEdge {
                        file_index,
                        from: from.clone(),
                        to,
                        span: entry.span,
                    });
                }
            }
        }
    }
    let mut reported: HashSet<(String, usize, String)> = HashSet::new();
    let mut diagnostics: Vec<(String, Diagnostic)> = Vec::new();
    for edge in &edges {
        let Some(mut path) = path_back(&adjacency, &edge.to, &edge.from) else {
            continue;
        };
        let mut cycle = vec![edge.from.clone()];
        cycle.append(&mut path);
        let message = format!(
            "circular dependency between packages: {}",
            cycle.join(" -> ")
        );
        let file = &sources.files[edge.file_index];
        let key = (file.relative_path.clone(), edge.span.start, message.clone());
        if !reported.insert(key) {
            continue;
        }
        let diagnostic = Diagnostic::error("M-1", message, edge.span).with_help(
            "merge the packages, move the shared declarations into a third package, or import a single declaration instead of the package",
        );
        diagnostics.push((file.relative_path.clone(), diagnostic));
    }
    sources.diagnostics.extend(diagnostics);
}
