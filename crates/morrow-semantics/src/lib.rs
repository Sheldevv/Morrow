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

/// Source of the predeclared traits. The checker parses it for type checking
/// and the interpreter parses it so trait default methods execute with normal
/// call semantics.
pub const BUILTIN_TRAITS_SOURCE: &str = r#"
trait Equatable {
    fn equals(self: view Self, other: view Self) -> Bool pure
}
trait Comparable : Equatable {
    fn compare(self: view Self, other: view Self) -> Int pure
    fn lessThan(self: view Self, other: view Self) -> Bool pure { return self.compare(other) < 0 }
    fn lessThanOrEqual(self: view Self, other: view Self) -> Bool pure { return self.compare(other) <= 0 }
    fn greaterThan(self: view Self, other: view Self) -> Bool pure { return self.compare(other) > 0 }
    fn greaterThanOrEqual(self: view Self, other: view Self) -> Bool pure { return self.compare(other) >= 0 }
}
trait ToText {
    fn toText(self: view Self) -> Text pure
}
trait Hash {
    fn hash(self: view Self) -> Int pure
}
trait Clone {
    fn clone(self: view Self) -> Self pure
}
trait Default {
    fn default() -> Self
}
trait Iterable<T> {
    fn iter(self: view Self) -> Iterator<T> pure
}
trait Iterator<T> {
    fn next(self: mut Self) -> Option<T>
}
trait Serializable {
    fn toJson(self: view Self) -> Json pure
}
trait Reader {
    fn readChunk(self: mut Self, maxBytes: Int) -> Result<List<Int>, IOError>
}
trait Writer {
    fn writeBytes(self: mut Self, bytes: List<Int>) -> Result<Int, IOError>
}
"#;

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
