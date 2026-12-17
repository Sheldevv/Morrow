//! The public surface of an importable library module.
//!
//! The CLI and the language server build a `ModuleApi` from a library package
//! (a `.mpk` header, a C header or a `.morrow` source), or from project source
//! files and logical packages, and pass it to the checker with
//! `check_with_modules`. Names are resolved once, when the module is built;
//! the importing checker only copies the resolved items into its own tables.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::check::{EnumInfo, FnSig, StructInfo};
use crate::ty::Ty;

#[derive(Clone, Debug, Default)]
pub struct ModuleApi {
    /// The primary name: a dependency name, a package name, or a file module path.
    pub name: String,
    /// Other importable spellings, such as the canonical package name or aliases.
    pub names: Vec<String>,
    /// Explicit logical package, when the module is backed by a package declaration.
    pub package: Option<String>,
    /// Path relative to the project root, using `/` separators.
    pub source_relative: Option<String>,
    /// Absolute source path when the module comes from a project source file.
    pub source_path: Option<PathBuf>,
    /// Dot path derived from the source file location (`entities.player`).
    pub file_module_path: Vec<String>,
    /// True for external library dependencies (only `pub` items are exported).
    pub is_dependency: bool,
    /// True for a synthetic module that merges every file of one logical package.
    pub is_package: bool,
    /// Names declared `pub(package)`; other names in the maps are `pub`.
    pub package_items: HashSet<String>,
    /// Names exported from several files of a package with different declarations.
    pub ambiguous: HashSet<String>,
    pub structs: HashMap<String, StructInfo>,
    pub enums: HashMap<String, EnumInfo>,
    pub aliases: HashMap<String, Ty>,
    pub functions: HashMap<String, FnSig>,
    pub methods: HashMap<(String, String), FnSig>,
    pub constants: HashMap<String, Ty>,
}

impl ModuleApi {
    pub fn has_type(&self, name: &str) -> bool {
        self.structs.contains_key(name)
            || self.enums.contains_key(name)
            || self.aliases.contains_key(name)
    }

    pub fn matches_name(&self, name: &str) -> bool {
        self.name == name || self.names.iter().any(|candidate| candidate == name)
    }

    pub fn has_any_item(&self, name: &str) -> bool {
        self.has_type(name)
            || self.functions.contains_key(name)
            || self.constants.contains_key(name)
    }

    /// Whether a declaration name in this module is visible to a file in
    /// `current_package`. Dependency modules only contain public items.
    pub fn name_visible_to(&self, name: &str, current_package: Option<&str>) -> bool {
        if self.is_dependency || !self.package_items.contains(name) {
            return true;
        }
        match (self.package.as_deref(), current_package) {
            (Some(declared), Some(current)) => declared == current,
            (None, None) => true,
            // A file with no package can still use `pub(package)` declarations
            // of another package-less file (file/default package).
            _ => false,
        }
    }

    /// A human-readable origin used in diagnostics.
    pub fn origin_label(&self) -> String {
        if self.is_package {
            format!("package `{}`", self.name)
        } else if self.is_dependency {
            format!("module `{}`", self.name)
        } else if !self.file_module_path.is_empty() {
            format!("module `{}`", self.file_module_path.join("."))
        } else {
            format!("module `{}`", self.name)
        }
    }
}
