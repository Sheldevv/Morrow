//! Language Server Protocol server for Morrow.
//!
//! The server is a thin layer over the same lexer, parser and checker as
//! `morrow check`. It speaks JSON-RPC over stdio and implements diagnostics,
//! completion, hover, signature help, definitions, document symbols, inlay
//! hints and semantic tokens. Project dependencies from `morrow.toml` are
//! loaded as modules, including `.mh` and C headers, so imported library names
//! type-check and complete.

pub mod builtins;
mod features;
pub mod json;
pub mod project;
mod server;
mod symbols;
mod text;

use std::collections::HashMap;

pub use project::{ExternalModule, Project};
pub use server::{run_stdio, Server};

use morrow_diagnostics::{has_errors, Diagnostic};
use morrow_semantics::{
    check_library_with_config, check_with_config, CheckConfig, ResolvedImports, Ty,
};
use morrow_syntax::{parse_program, OopMode, Program};

/// The result of parsing and checking one source file.
pub struct Analysis {
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    pub diagnostics: Vec<Diagnostic>,
    pub resolved_imports: ResolvedImports,
    pub parse_failed: bool,
}

/// Analyze a source file. A file with syntax errors is not type-checked, so the
/// diagnostics a user sees are the first real problem, not a cascade.
pub fn analyze(source: &str, library: bool) -> Analysis {
    analyze_with_modules(source, library, &[])
}

/// Analyze a source file with project dependency modules available to `use`.
pub fn analyze_with_modules(source: &str, library: bool, modules: &[ExternalModule]) -> Analysis {
    analyze_with_config(source, library, modules, CheckConfig::default())
}

/// Analyze a source file with project modules and OOP mode context. Import and
/// package resolution is done by the shared semantic checker, so editor
/// features follow the same rules as `morrow check`.
pub fn analyze_with_config(
    source: &str,
    library: bool,
    modules: &[ExternalModule],
    config: CheckConfig,
) -> Analysis {
    let parsed = parse_program(source);
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let apis: Vec<morrow_semantics::ModuleApi> =
        modules.iter().map(|module| module.api.clone()).collect();
    let checked = if parse_failed {
        morrow_semantics::CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
            conversions: HashMap::new(),
            resolved_imports: ResolvedImports::default(),
        }
    } else if library {
        check_library_with_config(&parsed.program, &apis, config)
    } else {
        check_with_config(&parsed.program, &apis, config)
    };
    diagnostics.extend(checked.diagnostics);
    Analysis {
        program: parsed.program,
        types: checked.types,
        diagnostics,
        resolved_imports: checked.resolved_imports,
        parse_failed,
    }
}

/// Parse `[language] oop_mode` without loading dependencies. Used when a file
/// is outside a full project context.
pub fn oop_mode_for_root(root: Option<&std::path::Path>) -> OopMode {
    root.and_then(|root| morrow_package::PackageManifest::load(root).ok())
        .and_then(|manifest| manifest.oop_mode().ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_mode_accepts_a_file_without_main() {
        let source = "pub fn add(a: Int, b: Int) -> Int = a + b\n";
        assert!(has_errors(&analyze(source, false).diagnostics));
        assert!(!has_errors(&analyze(source, true).diagnostics));
    }
}
