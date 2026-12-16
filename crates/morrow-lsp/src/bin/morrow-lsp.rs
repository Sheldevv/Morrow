//! Standalone Morrow language server (Language Server Protocol over stdio).
//!
//! Usage: `morrow-lsp`. Editors start this process and speak JSON-RPC on
//! stdin/stdout. `morrow lsp` runs the same server.

use std::process::ExitCode;

fn main() -> ExitCode {
    match morrow_lsp::run_stdio() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("morrow-lsp: {error}");
            ExitCode::from(1)
        }
    }
}
