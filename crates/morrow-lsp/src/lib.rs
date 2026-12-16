//! Language Server Protocol server for Morrow.
//!
//! The server is a thin layer over the same lexer, parser and checker as
//! `morrow check`. It speaks JSON-RPC over stdio and implements diagnostics,
//! completion, hover, signature help, definitions, document symbols, inlay
//! hints and semantic tokens. It is file-local: multi-file modules are not part
//! of the compiler yet, so cross-file navigation is not claimed.

pub mod builtins;
mod features;
pub mod json;
mod server;
mod symbols;
mod text;

use std::collections::HashMap;

pub use server::{run_stdio, Server};

use morrow_diagnostics::{has_errors, Diagnostic};
use morrow_semantics::Ty;
use morrow_syntax::{parse_program, Program};

/// The result of parsing and checking one source file.
pub struct Analysis {
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Analyze a source file. A file with syntax errors is not type-checked, so the
/// diagnostics a user sees are the first real problem, not a cascade.
pub fn analyze(source: &str, library: bool) -> Analysis {
    let parsed = parse_program(source);
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let checked = if parse_failed {
        morrow_semantics::CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
            conversions: HashMap::new(),
        }
    } else if library {
        morrow_semantics::check_library(&parsed.program)
    } else {
        morrow_semantics::check(&parsed.program)
    };
    diagnostics.extend(checked.diagnostics);
    Analysis {
        program: parsed.program,
        types: checked.types,
        diagnostics,
    }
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
