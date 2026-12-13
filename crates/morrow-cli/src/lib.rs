//! Shared driver for the `morrow` command.
//!
//! The library keeps the pipeline in one place so integration tests exercise
//! exactly what the binary does: parse, check, then interpret.

use std::collections::HashMap;
use std::path::Path;

use morrow_diagnostics::{has_errors, render_all, Diagnostic};
use morrow_interpreter::{run, run_tests, RunResult, TestOutcome};
use morrow_semantics::{check, Ty};
use morrow_syntax::{parse_program, Program};

pub struct Analysis {
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Analysis {
    pub fn has_errors(&self) -> bool {
        has_errors(&self.diagnostics)
    }

    pub fn render(&self, path: &str, source: &str) -> String {
        render_all(path, source, &self.diagnostics)
    }
}

pub fn analyze(source: &str) -> Analysis {
    let parsed = parse_program(source);
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let checked = if parse_failed {
        morrow_semantics::CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
        }
    } else {
        check(&parsed.program)
    };
    diagnostics.extend(checked.diagnostics);
    Analysis {
        program: parsed.program,
        types: checked.types,
        diagnostics,
    }
}

pub fn execute(program: &Program, types: &HashMap<usize, Ty>, args: Vec<String>) -> RunResult {
    run(program, types, args)
}

pub fn execute_tests(program: &Program, types: &HashMap<usize, Ty>) -> Vec<TestOutcome> {
    run_tests(program, types)
}

pub fn read_source(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("cannot read `{path}`: {error}"))
}

pub fn resolve_main_path(explicit: Option<&str>) -> Result<String, String> {
    if let Some(path) = explicit {
        return Ok(path.to_string());
    }
    if Path::new("src/main.morrow").exists() {
        return Ok("src/main.morrow".to_string());
    }
    if Path::new("main.morrow").exists() {
        return Ok("main.morrow".to_string());
    }
    Err("no input file; pass a `.morrow` file, or run `morrow new NAME`".to_string())
}

pub fn project_template(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.2.0\"\n\n[dependencies]\n")
}

pub const HELLO_TEMPLATE: &str = "fn main() {\n    print(\"Hello from Morrow!\")\n}\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_reports_parse_errors() {
        let analysis = analyze("fn main( {");
        assert!(analysis.has_errors());
    }

    #[test]
    fn analysis_accepts_hello() {
        let analysis = analyze(HELLO_TEMPLATE);
        assert!(!analysis.has_errors(), "{:?}", analysis.diagnostics);
    }
}
