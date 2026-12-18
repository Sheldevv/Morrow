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

pub use codegen::{NativeLibrary, NativeModule};
pub use target::{find_compiler, host_target, resolve, OptLevel, Target};

#[derive(Clone, Debug)]
pub struct BuildOptions {
    pub output: PathBuf,
    pub optimize: OptLevel,
    pub target: Target,
    pub cc: Option<String>,
    /// Keep the generated C at this path.
    pub emit_c: Option<PathBuf>,
    /// Files embedded into the executable and extracted at startup.
    pub assets: Vec<(String, Vec<u8>)>,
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

/// Generate C source with imported library modules available through `use`.
pub fn generate_c_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    modules: &[NativeModule],
    libraries: &[NativeLibrary],
) -> Result<String, NativeError> {
    codegen::generate_with_modules(program, types, modules, libraries)
        .map_err(NativeError::Diagnostics)
}

/// Generate C source with imported library modules and embedded assets.
pub fn generate_c_with_modules_and_assets(
    program: &Program,
    types: &HashMap<usize, Ty>,
    modules: &[NativeModule],
    libraries: &[NativeLibrary],
    assets: &[(String, Vec<u8>)],
) -> Result<String, NativeError> {
    codegen::generate_with_modules_and_assets(program, types, modules, libraries, assets)
        .map_err(NativeError::Diagnostics)
}

/// Compile a checked program to a native executable.
pub fn build(
    program: &Program,
    types: &HashMap<usize, Ty>,
    options: &BuildOptions,
) -> Result<BuildReport, NativeError> {
    build_with_modules(program, types, options, &[], &[])
}

/// Compile a checked program with library modules and C libraries.
pub fn build_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    options: &BuildOptions,
    modules: &[NativeModule],
    libraries: &[NativeLibrary],
) -> Result<BuildReport, NativeError> {
    let source = generate_c_with_modules_and_assets(program, types, modules, libraries, &options.assets)?;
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

    // C headers and native libraries travel with the package. Write them to a
    // private directory so the C compiler sees one stable include and link set.
    let ffi_dir = std::env::temp_dir().join(format!(
        "morrow-native-libs-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0)
    ));
    let mut include_dir: Option<PathBuf> = None;
    let mut link_paths: Vec<PathBuf> = Vec::new();
    let mut dynamic_files: Vec<(PathBuf, String)> = Vec::new();
    let mut any_library = false;
    let mut any_dynamic = false;
    for library in libraries {
        if !library.headers.is_empty() {
            let dir = ffi_dir.join("include");
            for (name, bytes) in &library.headers {
                let path = dir.join(name);
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&path, bytes);
            }
            include_dir = Some(dir);
        }
        for (name, bytes) in &library.libraries {
            let dir = ffi_dir.join("lib");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(name);
            let _ = std::fs::write(&path, bytes);
            link_paths.push(path.clone());
            if library.dynamic {
                any_dynamic = true;
                dynamic_files.push((path, name.clone()));
            }
            any_library = true;
        }
    }

    let mut command = compiler.command();
    command.arg("-std=c11").arg(options.optimize.flag());
    if let Some(dir) = &include_dir {
        command.arg("-I").arg(dir);
    }
    command.arg("-o").arg(&options.output).arg(&c_path);
    for path in &link_paths {
        command.arg(path);
    }
    if any_library {
        match options.target.os {
            "windows" => {
                command.arg("-lopengl32").arg("-lgdi32").arg("-lwinmm");
            }
            "linux" => {
                if compiler_has_library(&compiler, "libX11.so") {
                    command.arg("-lX11");
                }
                if compiler_has_library(&compiler, "libGL.so") {
                    command.arg("-lGL");
                }
                command.arg("-lpthread").arg("-ldl").arg("-lrt");
            }
            "macos" => {
                for framework in ["OpenGL", "Cocoa", "IOKit", "CoreVideo", "CoreFoundation"] {
                    command.arg("-framework").arg(framework);
                }
            }
            _ => {}
        }
    }
    if any_dynamic {
        if options.target.os == "linux" {
            command.arg("-Wl,-rpath,$ORIGIN");
        } else if options.target.os == "macos" {
            command.arg("-Wl,-rpath,@executable_path");
        }
    }
    command.arg("-lm");
    let output = command
        .output()
        .map_err(|error| NativeError::Toolchain(format!("cannot run the C compiler: {error}")))?;
    if let Some(path) = &temporary {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(&ffi_dir);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(NativeError::Toolchain(format!(
            "the C compiler failed:\n{stderr}"
        )));
    }
    // A dynamic library must sit next to the executable to be found at run time.
    if !dynamic_files.is_empty() {
        let parent = options
            .output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = &dynamic_files;
        for library in libraries {
            if !library.dynamic {
                continue;
            }
            for (name, bytes) in &library.libraries {
                let _ = std::fs::write(parent.join(name), bytes);
            }
        }
    }
    Ok(BuildReport {
        output: options.output.clone(),
        compiler: compiler.description,
        c_source: options.emit_c.clone(),
    })
}

fn compiler_has_library(compiler: &target::Compiler, name: &str) -> bool {
    let flag = format!("-print-file-name={name}");
    let Ok(output) = compiler.command().arg(&flag).output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let found = String::from_utf8_lossy(&output.stdout).trim().to_string();
    !found.is_empty() && found != flag && found != name && Path::new(&found).exists()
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
            checked("fn main() {\n    let xs = [1.5, 2.5]\n    print(xs.len())\n}\n");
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
    fn builds_and_runs_trailing_lambdas_when_a_compiler_exists() {
        if !host_toolchain_available() {
            return;
        }
        let (program, types) = checked(
            "fn drawing(draw: fn() -> Unit) {\n    print(\"before\")\n    draw()\n    print(\"after\")\n}\nfn map2(x: Int, f: fn(Int) -> Int) -> Int {\n    return f(x)\n}\nfn main() {\n    drawing {\n        print(\"inside\")\n    }\n    print(map2(3, |x| x * 2))\n}\n",
        );
        let c = generate_c(&program, &types).expect("generate");
        assert!(c.contains("MClosure"), "{c}");
        let directory = std::env::temp_dir().join(format!(
            "morrow-native-closure-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let output = directory.join("app");
        build(
            &program,
            &types,
            &BuildOptions {
                output: output.clone(),
                optimize: OptLevel::O0,
                target: host_target(),
                cc: None,
                emit_c: Some(directory.join("app.c")),
                assets: Vec::new(),
            },
        )
        .expect("build");
        let result = Command::new(&output).output().expect("run");
        assert!(result.status.success(), "exit {:?}", result.status.code());
        assert_eq!(
            String::from_utf8_lossy(&result.stdout),
            "before\ninside\nafter\n6\n"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn builds_and_runs_with_embedded_assets_when_a_compiler_exists() {
        if !host_toolchain_available() {
            return;
        }
        let (program, types) = checked("fn main() {\n    print(\"assets ok\")\n}\n");
        let directory = std::env::temp_dir().join(format!(
            "morrow-native-assets-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let output = directory.join("app");
        let report = build(
            &program,
            &types,
            &BuildOptions {
                output: output.clone(),
                optimize: OptLevel::O0,
                target: host_target(),
                cc: None,
                emit_c: Some(directory.join("app.c")),
                assets: vec![("assets/hello.txt".to_string(), b"hello asset".to_vec())],
            },
        )
        .expect("build");
        let generated = std::fs::read_to_string(directory.join("app.c")).unwrap();
        assert!(generated.contains("m_assets_prepare"), "{generated}");
        assert!(generated.contains("assets/hello.txt"), "{generated}");
        let result = Command::new(&report.output).output().expect("run");
        assert!(
            result.status.success(),
            "exit {:?}, stderr {}",
            result.status.code(),
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&result.stdout), "assets ok\n");
        let _ = std::fs::remove_dir_all(directory);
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
                assets: Vec::new(),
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
