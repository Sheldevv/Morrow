//! Name resolution and type checking for Morrow.
//!
//! The checker is the semantic authority for the interpreter. It builds a
//! symbol table, resolves every declaration, and checks every function body.
//! It also records the type of each expression, keyed by its source offset, so
//! the interpreter can resolve constructs that need an expected type (leading
//! dot variants and empty containers).

pub mod check;
pub mod module;
pub mod project;
pub mod ty;

pub use check::{
    check, check_library, check_library_with_config, check_library_with_modules, check_with_config,
    check_with_modules, module_api, CheckConfig, CheckResult, EnumInfo, FnSig, Mode, ParamInfo,
    ResolvedImports, StructInfo, UnqualifiedImport,
};
pub use module::ModuleApi;
pub use project::{
    build_project_sources, check_config_for, file_module_path, source_files, ProjectFile,
    ProjectSources,
};
pub use ty::{capability, Ty, CAPABILITIES};
