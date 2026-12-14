//! Native code generation: checked Morrow to C11 to a machine-code executable.
//!
//! This backend is AOT and standalone: it emits C, drives the system C compiler,
//! and leaves no Morrow runtime, VM or source file in the output. It supports a
//! documented core (see `codegen.rs`); other constructs are refused with `N001`
//! instead of being compiled with different behaviour.
//!
//! Why C: it is present on nearly every platform, it is a stable and audit-able
//! target, and it gives cross-compilation without a second code generator per
//! architecture. The cost is that code quality follows the C compiler. A
//! direct machine-code backend (Cranelift) remains the next step; the
//! conformance suite is the contract either backend must meet.

pub mod codegen;
pub mod target;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use morrow_diagnostics::Diagnostic;
use morrow_semantics::Ty;
use morrow_syntax::Program;

pub use target::{find_compiler, host_target, resolve, OptLevel, Target};

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub output: PathBuf,
    pub optimize: OptLevel,
    pub target: Target,
    pub cc: Option<String>,
    /// Keep the generated C at this path.
    pub emit_c: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub output: PathBuf,
    pub compiler: String,
    pub c_source: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub enum NativeError {
    /// The program uses a construct outside the direct native tier.
    Diagnostics(Vec<Diagnostic>),
    /// The C toolchain is missing, or it rejected the generated source.
    Toolchain(String),
    /// A file could not be written or read.
    Io(String),
}

impl std::fmt::Display for NativeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NativeError::Diagnostics(diagnostics) => {
                write!(f, "{} native backend diagnostic(s)", diagnostics.len())
            }
            NativeError::Toolchain(message) => write!(f, "{message}"),
            NativeError::Io(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for NativeError {}

/// Generate C source without compiling it.
pub fn generate_c(program: &Program, types: &HashMap<usize, Ty>) -> Result<String, NativeError> {
    codegen::generate(program, types).map_err(NativeError::Diagnostics)
}

/// Compile a checked program to a native executable.
pub fn build(
    program: &Program,
    types: &HashMap<usize, Ty>,
    options: &BuildOptions,
) -> Result<BuildReport, NativeError> {
    let source = generate_c(program, types)?;
    let compiler = find_compiler(&options.target, options.cc.as_deref()).ok_or_else(|| {
        NativeError::Toolchain(format!(
            "no C compiler found for target `{}`. Install `{}-gcc`, set {}, or pass --cc PATH.",
            options.target.name,
            options.target.triple,
            options.target.cc_env()
        ))
    })?;
    let temporary = if options.emit_c.is_none() {
        Some(std::env::temp_dir().join(format!(
            "morrow-native-{}-{}.c",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.subsec_nanos())
                .unwrap_or(0)
        )))
    } else {
        None
    };
    let c_path = options
        .emit_c
        .clone()
        .or_else(|| temporary.clone())
        .expect("a temporary C path");
    if let Some(parent) = c_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| {
                NativeError::Io(format!("cannot create `{}`: {error}", parent.display()))
            })?;
        }
    }
    std::fs::write(&c_path, &source).map_err(|error| {
        NativeError::Io(format!("cannot write `{}`: {error}", c_path.display()))
    })?;
    if let Some(parent) = options.output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| {
                NativeError::Io(format!("cannot create `{}`: {error}", parent.display()))
            })?;
        }
    }

    let mut command = compiler.command();
    command
        .arg("-std=c11")
        .arg(options.optimize.flag())
        .arg("-o")
        .arg(&options.output)
        .arg(&c_path)
        .arg("-lm");
    let output = command
        .output()
        .map_err(|error| NativeError::Toolchain(format!("cannot run the C compiler: {error}")))?;
    if let Some(path) = &temporary {
        let _ = std::fs::remove_file(path);
    }
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(NativeError::Toolchain(format!(
            "the C compiler failed:\n{stderr}"
        )));
    }
    Ok(BuildReport {
        output: options.output.clone(),
        compiler: compiler.description,
        c_source: options.emit_c.clone(),
    })
}

/// True when the machine can build native executables for the host.
pub fn host_toolchain_available() -> bool {
    find_compiler(&host_target(), None).is_some()
}

pub fn output_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_semantics::check;
    use morrow_syntax::parse_program;
    use std::process::Command;

    fn checked(source: &str) -> (Program, HashMap<usize, Ty>) {
        let parsed = parse_program(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check(&parsed.program);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        (parsed.program, checked.types)
    }

    #[test]
    fn generates_checked_arithmetic_for_int_math() {
        let (program, types) = checked("fn main() {\n    print(2 + 3)\n}\n");
        let c = generate_c(&program, &types).expect("generate");
        assert!(c.contains("m_add_int"), "{c}");
        assert!(c.contains("m_print_int"), "{c}");
    }

    #[test]
    fn refuses_collections_with_a_clear_code() {
        let (program, types) =
            checked("fn main() {\n    let xs = [1, 2]\n    print(xs.len())\n}\n");
        let error = generate_c(&program, &types).expect_err("refused");
        match error {
            NativeError::Diagnostics(diagnostics) => {
                assert_eq!(diagnostics[0].code, "N001");
                assert!(diagnostics[0].message.contains("native backend"));
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn builds_and_runs_a_native_program_when_a_compiler_exists() {
        if !host_toolchain_available() {
            return;
        }
        let (program, types) = checked(
            "fn fib(n: Int) -> Int {\n    if n < 2 { return n }\n    return fib(n - 1) + fib(n - 2)\n}\nfn main() {\n    print(\"fib {fib(10)}\")\n}\n",
        );
        let directory =
            std::env::temp_dir().join(format!("morrow-native-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let output = directory.join("app");
        let report = build(
            &program,
            &types,
            &BuildOptions {
                output: output.clone(),
                optimize: OptLevel::O2,
                target: host_target(),
                cc: None,
                emit_c: Some(directory.join("app.c")),
            },
        )
        .expect("build");
        assert!(report.output.exists());
        let result = Command::new(&output).output().expect("run");
        assert!(
            result.status.success(),
            "exit {:?}, stderr {}",
            result.status.code(),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&result.stdout), "fib 55\n");
        let _ = std::fs::remove_dir_all(directory);
    }
}
