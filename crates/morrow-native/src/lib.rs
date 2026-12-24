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
    let source =
        generate_c_with_modules_and_assets(program, types, modules, libraries, &options.assets)?;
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

    let mut attempt = compile_attempt(options, &compiler, &c_path, libraries, false)?;
    if !attempt.output.status.success()
        && libraries.iter().any(|library| library.fallback.is_some())
    {
        attempt = compile_attempt(options, &compiler, &c_path, libraries, true)?;
    }
    if let Some(path) = &temporary {
        let _ = std::fs::remove_file(path);
    }
    if !attempt.output.status.success() {
        let stderr = String::from_utf8_lossy(&attempt.output.stderr);
        return Err(NativeError::Toolchain(format!(
            "the C compiler failed:\n{stderr}"
        )));
    }
    // A dynamic library must sit next to the executable to be found at run time.
    if !attempt.dynamic_files.is_empty() {
        let parent = options
            .output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        for (name, bytes) in &attempt.dynamic_files {
            let _ = std::fs::write(parent.join(name), bytes);
            if let Some(soname) = elf_soname(bytes) {
                if soname != *name && !soname.contains('/') && !soname.contains('\\') {
                    let _ = std::fs::write(parent.join(soname), bytes);
                }
            }
        }
    }
    Ok(BuildReport {
        output: options.output.clone(),
        compiler: compiler.description,
        c_source: options.emit_c.clone(),
    })
}

struct CompileAttempt {
    output: std::process::Output,
    dynamic_files: Vec<(String, Vec<u8>)>,
}

/// Write package headers and libraries to a private directory and invoke the
/// C compiler. With `use_fallback`, each library that has an alternate shared
/// library uses that alternate instead of its preferred archive.
fn compile_attempt(
    options: &BuildOptions,
    compiler: &target::Compiler,
    c_path: &Path,
    libraries: &[NativeLibrary],
    use_fallback: bool,
) -> Result<CompileAttempt, NativeError> {
    let ffi_dir = std::env::temp_dir().join(format!(
        "morrow-native-libs-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0),
        if use_fallback { 1 } else { 0 }
    ));
    let mut include_dir: Option<PathBuf> = None;
    let mut link_paths: Vec<PathBuf> = Vec::new();
    let mut dynamic_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut any_library = false;
    let mut any_dynamic = false;
    for library in libraries {
        let selected = if use_fallback {
            library.fallback.as_deref().unwrap_or(library)
        } else {
            library
        };
        if !selected.headers.is_empty() {
            let dir = ffi_dir.join("include");
            for (name, bytes) in &selected.headers {
                let path = dir.join(name);
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&path, bytes);
            }
            include_dir = Some(dir);
        }
        for (name, bytes) in &selected.libraries {
            let dir = ffi_dir.join("lib");
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(name);
            let _ = std::fs::write(&path, bytes);
            link_paths.push(path);
            if selected.dynamic {
                any_dynamic = true;
                dynamic_files.push((name.clone(), bytes.clone()));
            }
            any_library = true;
        }
    }

    let mut command = compiler.command();
    command.arg("-std=c11").arg(options.optimize.flag());
    if let Some(dir) = &include_dir {
        command.arg("-I").arg(dir);
    }
    command.arg("-o").arg(&options.output).arg(c_path);
    for path in &link_paths {
        command.arg(path);
    }
    if any_library {
        match options.target.os {
            "windows" => {
                command.arg("-lopengl32").arg("-lgdi32").arg("-lwinmm");
            }
            "linux" => {
                if compiler_has_library(compiler, "libX11.so") {
                    command.arg("-lX11");
                }
                if compiler_has_library(compiler, "libGL.so") {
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
            command.arg("-Wl,--allow-shlib-undefined");
            command.arg("-Wl,-rpath,$ORIGIN");
        } else if options.target.os == "macos" {
            command.arg("-Wl,-rpath,@executable_path");
        }
    }
    command.arg("-lm");
    let output = command
        .output()
        .map_err(|error| NativeError::Toolchain(format!("cannot run the C compiler: {error}")))?;
    let _ = std::fs::remove_dir_all(&ffi_dir);
    Ok(CompileAttempt {
        output,
        dynamic_files,
    })
}

/// Read the `DT_SONAME` string from a little-endian ELF64 shared library, so
/// the packaged file can also be copied under the name the linker records.
fn elf_soname(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 64 || &bytes[..4] != b"\x7fELF" || bytes[4] != 2 || bytes[5] != 1 {
        return None;
    }
    let u16_at = |offset: usize| -> Option<usize> {
        Some(u16::from_le_bytes(bytes.get(offset..offset + 2)?.try_into().ok()?) as usize)
    };
    let u32_at = |offset: usize| -> Option<usize> {
        Some(u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?) as usize)
    };
    let u64_at = |offset: usize| -> Option<usize> {
        usize::try_from(u64::from_le_bytes(
            bytes.get(offset..offset + 8)?.try_into().ok()?,
        ))
        .ok()
    };
    let section_offset = u64_at(0x28)?;
    let section_entry_size = u16_at(0x3a)?;
    let section_count = u16_at(0x3c)?;
    if section_entry_size < 0x40 {
        return None;
    }
    let section = |index: usize| -> Option<usize> {
        let offset = section_offset.checked_add(index.checked_mul(section_entry_size)?)?;
        if offset.checked_add(section_entry_size)? <= bytes.len() {
            Some(offset)
        } else {
            None
        }
    };
    for index in 0..section_count {
        let header = section(index)?;
        if u32_at(header + 4)? != 6 {
            continue;
        }
        let dynamic_offset = u64_at(header + 0x18)?;
        let dynamic_size = u64_at(header + 0x20)?;
        let string_index = u32_at(header + 0x28)?;
        let strings = section(string_index)?;
        let strings_offset = u64_at(strings + 0x18)?;
        let strings_size = u64_at(strings + 0x20)?;
        let strings_end = strings_offset.checked_add(strings_size)?;
        if strings_end > bytes.len() {
            return None;
        }
        let mut offset = dynamic_offset;
        let dynamic_end = dynamic_offset.checked_add(dynamic_size)?;
        if dynamic_end > bytes.len() {
            return None;
        }
        while offset + 16 <= dynamic_end {
            let tag = u64_at(offset)?;
            let value = u64_at(offset + 8)?;
            if tag == 14 {
                let start = strings_offset.checked_add(value)?;
                if start >= strings_end {
                    return None;
                }
                let end = bytes[start..strings_end]
                    .iter()
                    .position(|byte| *byte == 0)?
                    + start;
                return String::from_utf8(bytes[start..end].to_vec()).ok();
            }
            if tag == 0 {
                break;
            }
            offset += 16;
        }
    }
    None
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
    fn generates_maps() {
        let (program, types) = checked(
            "fn main() {\n    var values: Map<Text, Int> = Map.new()\n    print(values.len())\n}\n",
        );
        let c = generate_c(&program, &types).expect("generate");
        assert!(c.contains("MRtMap"), "{c}");
    }

    #[test]
    fn refuses_contracts_with_a_clear_code() {
        let (program, types) = checked(
            "fn positive(x: Int) -> Int requires x > 0 { return x }\nfn main() { print(positive(1)) }\n",
        );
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
    fn generates_generic_lists() {
        let (program, types) =
            checked("fn main() {\n    let xs = [1.5, 2.5]\n    print(xs.len())\n}\n");
        let c = generate_c(&program, &types).expect("generate");
        assert!(c.contains("m_list_0_of"), "{c}");
        assert!(c.contains("m_list_0_get"), "{c}");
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
        let directory =
            std::env::temp_dir().join(format!("morrow-native-closure-test-{}", std::process::id()));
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
        let directory =
            std::env::temp_dir().join(format!("morrow-native-assets-test-{}", std::process::id()));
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
