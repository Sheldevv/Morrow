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

use morrow_interpreter::ffi::{FfiFunction, FfiType};
use morrow_interpreter::RuntimeModule;
use morrow_package::{
    c_abi_descriptor, cache_stem, import_name, surface_from_directory, surface_from_package,
    CAbiType, DependencySpec, PackageId, PackageManifest, PackageReader, PackageSurface,
    ProjectType,
};
use morrow_semantics::{ModuleApi, ProjectSources, Ty};
use morrow_syntax::{parse_program, ItemKind, OopMode, Program};

#[derive(Default)]
pub struct LoadedModules {
    pub apis: Vec<ModuleApi>,
    pub runtime: Vec<RuntimeModule>,
    pub warnings: Vec<String>,
    /// Package module failures that must stop the command instead of falling
    /// back to a synthetic binding surface.
    pub errors: Vec<String>,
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
    /// Prebuilt loadable shared libraries keyed by `native/<platform>/`.
    pub shared: BTreeMap<String, Vec<(String, Vec<u8>)>>,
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

    /// Prebuilt shared libraries and C ABI descriptors for a VM-fused target.
    /// Returns `Ok(None)` for pure-Morrow applications.
    pub fn vm_fused_native_for_target(
        &self,
        target_id: &str,
    ) -> Result<
        Option<(
            Vec<(String, Vec<u8>)>,
            Vec<FfiFunction>,
            Vec<morrow_interpreter::ffi::FfiStruct>,
        )>,
        String,
    > {
        let platform_dirs = runtime_platform_dirs(target_id).ok_or_else(|| {
            format!("`{target_id}` has no MorrowVM runtime target mapping for packaged C libraries")
        })?;
        let dependencies: Vec<&NativeDependency> = self
            .native
            .iter()
            .filter(|dep| dep.library.is_some())
            .collect();
        if dependencies.is_empty() {
            return Ok(None);
        }
        let platform = if target_id.starts_with("windows") {
            "windows"
        } else {
            "unix"
        };
        let mut libraries: Vec<(String, Vec<u8>)> = Vec::new();
        let mut functions: BTreeMap<String, FfiFunction> = BTreeMap::new();
        let mut structs: BTreeMap<String, morrow_interpreter::ffi::FfiStruct> = BTreeMap::new();
        for dep in dependencies {
            let name = dep
                .names
                .first()
                .cloned()
                .unwrap_or_else(|| "native library".to_string());
            let checked = platform_dirs
                .iter()
                .map(|dir| format!("native/{dir}/"))
                .collect::<Vec<_>>()
                .join(", ");
            let selected: Vec<(String, Vec<u8>)> = if dep.platforms.is_empty() {
                Vec::new()
            } else {
                platform_dirs
                    .iter()
                    .find_map(|dir| dep.shared.get(dir))
                    .cloned()
                    .unwrap_or_default()
            };
            if selected.is_empty() {
                let has_target_dir = platform_dirs
                    .iter()
                    .any(|dir| dep.platforms.contains_key(dir));
                if has_target_dir {
                    return Err(format!(
                        "packaged C library `{name}` has no prebuilt shared library for target `{target_id}` (checked {checked}); VM-fused builds load a .so/.dylib/.dll at runtime. Package the target shared library under native/<platform>/ or use the existing native build mode"
                    ));
                }
                return Err(format!(
                    "packaged C library `{name}` has no native libraries for target `{target_id}` (checked {checked}); add the target shared library under native/<platform>/ or use a different build mode"
                ));
            }
            for (file, bytes) in selected {
                if let Some((_, existing)) =
                    libraries.iter().find(|(existing, _)| existing == &file)
                {
                    if existing != &bytes {
                        return Err(format!(
                            "two packaged C libraries provide different files named `{file}`; rename one so the VM-fused bundle has unique library file names"
                        ));
                    }
                    continue;
                }
                libraries.push((file, bytes));
            }
            let headers: Vec<String> = dep
                .library
                .as_ref()
                .map(|library| {
                    library
                        .headers
                        .iter()
                        .filter_map(|(_, bytes)| String::from_utf8(bytes.clone()).ok())
                        .collect()
                })
                .unwrap_or_default();
            let descriptor = c_abi_descriptor(&headers, platform);
            for structure in descriptor.structs {
                structs.entry(structure.name.clone()).or_insert_with(|| {
                    morrow_interpreter::ffi::FfiStruct {
                        name: structure.name,
                        size: structure.size,
                        align: structure.align,
                        fields: structure
                            .fields
                            .iter()
                            .map(|field| morrow_interpreter::ffi::FfiField {
                                name: field.name.clone(),
                                offset: field.offset,
                                ty: map_c_abi_type(&field.ty),
                            })
                            .collect(),
                    }
                });
            }
            for function in descriptor.functions {
                functions
                    .entry(function.name.clone())
                    .or_insert(FfiFunction {
                        name: function.name,
                        params: function.params.iter().map(map_c_abi_type).collect(),
                        ret: map_c_abi_type(&function.ret),
                    });
            }
        }
        Ok(Some((
            libraries,
            functions.into_values().collect(),
            structs.into_values().collect(),
        )))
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

#[derive(Default)]
struct NativeCollection {
    host: Option<morrow_native::NativeLibrary>,
    platforms: BTreeMap<String, morrow_native::NativeLibrary>,
    shared: BTreeMap<String, Vec<(String, Vec<u8>)>>,
}

fn runtime_platform_dirs(target_id: &str) -> Option<Vec<String>> {
    let target = crate::runtime::resolve_runtime_target(target_id)?;
    let architecture = match target.arch {
        "x86" | "i686" => "x86",
        other => other,
    };
    match target.platform {
        "windows" => Some(vec![
            format!("windows-{architecture}-mingw"),
            format!("windows-{architecture}"),
        ]),
        "macos" => Some(vec![format!("macos-{architecture}")]),
        other => Some(vec![format!("{other}-{architecture}")]),
    }
}

fn map_c_abi_type(ty: &CAbiType) -> FfiType {
    match ty {
        CAbiType::Void => FfiType::Void,
        CAbiType::Int(8, true) => FfiType::I8,
        CAbiType::Int(8, false) => FfiType::U8,
        CAbiType::Int(16, true) => FfiType::I16,
        CAbiType::Int(16, false) => FfiType::U16,
        CAbiType::Int(32, true) => FfiType::I32,
        CAbiType::Int(32, false) => FfiType::U32,
        CAbiType::Int(_, true) => FfiType::I64,
        CAbiType::Int(_, false) => FfiType::U64,
        CAbiType::Float(32) => FfiType::F32,
        CAbiType::Float(_) => FfiType::F64,
        CAbiType::Bool => FfiType::Bool,
        CAbiType::Char => FfiType::Char,
        CAbiType::Text => FfiType::Text,
        CAbiType::TextList => FfiType::TextList,
        CAbiType::IntList(bits, _) if *bits <= 32 => FfiType::IntList32,
        CAbiType::IntList(_, _) => FfiType::IntList64,
        CAbiType::Pointer => FfiType::Pointer,
        CAbiType::Struct(name) => FfiType::Struct { name: name.clone() },
        CAbiType::StructPointer(name) => FfiType::StructPointer { name: name.clone() },
        CAbiType::Array(element, length) => FfiType::Array {
            element: Box::new(map_c_abi_type(element)),
            length: *length,
        },
        CAbiType::Unsupported => FfiType::Unsupported,
    }
}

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
            Err(DependencyLoadError::Module(error)) => {
                loaded.errors.push(format!("dependency `{name}`: {error}"));
                continue;
            }
            Err(DependencyLoadError::Warning(error)) => {
                loaded
                    .warnings
                    .push(format!("dependency `{name}`: {error}"));
                continue;
            }
        };
        let (surface, canonical, bytecode, native, native_platforms, native_shared) =
            match dependency {
                Dependency::Directory { surface, native } => {
                    let collection = native.unwrap_or_default();
                    (
                        surface,
                        None,
                        None,
                        collection.host,
                        collection.platforms,
                        collection.shared,
                    )
                }
                Dependency::Package {
                    surface,
                    canonical,
                    bytecode,
                    native,
                } => {
                    let collection = native.unwrap_or_default();
                    (
                        surface,
                        canonical,
                        bytecode,
                        collection.host,
                        collection.platforms,
                        collection.shared,
                    )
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
            shared: native_shared,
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

enum DependencyLoadError {
    /// The dependency cannot be used, but loading continues without it.
    Warning(String),
    /// A package module is corrupt or does not match what the package
    /// declares. Falling back to header stubs would hide the packaging error.
    Module(String),
}

impl From<String> for DependencyLoadError {
    fn from(message: String) -> Self {
        DependencyLoadError::Warning(message)
    }
}

fn load_dependency(
    root: &Path,
    name: &str,
    spec: &DependencySpec,
) -> Result<Dependency, DependencyLoadError> {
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
        )
        .into());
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

fn package_declared_bytecode(reader: &PackageReader) -> Result<Option<String>, String> {
    let package = &reader.manifest().package.name;
    let metadata_path = "metadata/package.toml";
    if !reader
        .entry_paths()
        .iter()
        .any(|path| path == metadata_path)
    {
        return Ok(None);
    }
    let bytes = reader.read(metadata_path).map_err(|error| {
        format!("package `{package}` has unreadable `{metadata_path}`: {error}")
    })?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| format!("package `{package}` has non-UTF-8 `{metadata_path}`: {error}"))?;
    let metadata: toml::Value = toml::from_str(text).map_err(|error| {
        format!("package `{package}` has invalid TOML in `{metadata_path}`: {error}")
    })?;
    match metadata.get("bytecode") {
        None => Ok(None),
        Some(toml::Value::String(entry)) if !entry.is_empty() => Ok(Some(entry.clone())),
        Some(toml::Value::String(_)) => Err(format!(
            "package `{package}` has an empty `bytecode` entry in `{metadata_path}`"
        )),
        Some(_) => Err(format!(
            "package `{package}` has a non-string `bytecode` entry in `{metadata_path}`"
        )),
    }
}

fn package_dependency(reader: PackageReader) -> Result<Dependency, DependencyLoadError> {
    let package = reader.manifest().package.name.clone();
    let canonical = Some(package.clone());
    let native = if reader.project_type() == ProjectType::NativeLibrary {
        collect_package_native(&reader)
    } else {
        None
    };
    let declared_bytecode =
        package_declared_bytecode(&reader).map_err(DependencyLoadError::Module)?;
    let expected_entry = declared_bytecode
        .clone()
        .unwrap_or_else(|| "bytecode/lib.mbc".to_string());
    let has_entry = reader
        .entry_paths()
        .iter()
        .any(|path| path == &expected_entry);
    let expects_bytecode =
        reader.project_type() == ProjectType::Library || declared_bytecode.is_some();
    let bytecode = if has_entry {
        let module = reader.read_bytecode(&expected_entry).map_err(|error| {
            DependencyLoadError::Module(format!(
                "package `{package}` has invalid bytecode entry `{expected_entry}`: {error}"
            ))
        })?;
        Some(RuntimeSource {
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
        })
    } else if expects_bytecode {
        let reason = if declared_bytecode.is_some() {
            "declares a Morrow module in `metadata/package.toml` but is missing"
        } else {
            "is missing required"
        };
        return Err(DependencyLoadError::Module(format!(
            "package `{package}` {reason} bytecode entry `{expected_entry}`; rebuild the package to include its compiled Morrow module"
        )));
    } else {
        None
    };
    let surface = surface_from_package(&reader)
        .map_err(|error| DependencyLoadError::Warning(error.to_string()))?;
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
    shared: Vec<(String, Vec<u8>)>,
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
    let shared = platform_libs
        .iter()
        .filter(|(_, bundle)| !bundle.shared.is_empty())
        .map(|(platform, bundle)| (platform.clone(), bundle.shared.clone()))
        .collect();
    let platforms = platform_libs
        .into_iter()
        .map(|(platform, bundle)| (platform, build_native_library(headers.clone(), bundle)))
        .collect();
    Some(NativeCollection {
        host: Some(library),
        platforms,
        shared,
    })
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

fn is_shared_library_file(name: &str) -> bool {
    let lower = name.to_lowercase();
    if lower.ends_with(".a") || lower.ends_with(".lib") || lower.contains(".dll.a") {
        return false;
    }
    lower.ends_with(".dll") || lower.ends_with(".dylib") || lower.contains(".so")
}

fn platform_bundle_from_candidates(
    candidates: &[(String, String)],
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
) -> Option<PlatformBundle> {
    let mut shared = Vec::new();
    for (name, path) in candidates {
        if !is_shared_library_file(name) {
            continue;
        }
        if let Some(bytes) = read(path) {
            if !shared
                .iter()
                .any(|(existing, _): &(String, Vec<u8>)| existing == name)
            {
                shared.push((name.clone(), bytes));
            }
        }
    }
    let (name, path, is_dynamic) = pick_library(candidates)?;
    let bytes = read(path)?;
    let mut bundle = PlatformBundle {
        libraries: vec![(name.to_string(), bytes)],
        dynamic: is_dynamic,
        fallback: None,
        shared,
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
