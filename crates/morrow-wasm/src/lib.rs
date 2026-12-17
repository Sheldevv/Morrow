//! WebAssembly entry point for the Morrow online playground.
//!
//! The playground runs the same parser, type checker and execution engines as
//! the native CLI: the tree-walking interpreter, the bytecode VM and the C11
//! code generator of the native backend. Input and output cross the
//! WebAssembly boundary as UTF-8 bytes in linear memory. Each run returns a JSON
//! object with the compiler diagnostics, stdout, stderr, exit code, test
//! results (and generated C source for the native engine).
//!
//! The JavaScript glue calls `morrow_alloc`, copies the source into linear
//! memory, calls `morrow_run_engine`, reads the JSON result with
//! `morrow_result_ptr` and `morrow_result_len`, and releases the source buffer
//! with `morrow_free`. `morrow_run` keeps the original interpreter-only entry
//! point.

use std::collections::HashMap;
use std::sync::Mutex;

use morrow_bytecode::{encode, Asset, Module};
use morrow_diagnostics::{has_errors, render_all};
use morrow_interpreter::{run_tests_with_conversions, run_with_stdin_and_conversions, TestOutcome};
use morrow_native::{generate_c, NativeError};
use morrow_semantics::{check, CheckResult};
use morrow_syntax::{parse_program, ItemKind};
use morrow_vm::load as load_bytecode;

/// Name used in diagnostics, the same way the CLI reports a source file.
const SOURCE_NAME: &str = "main.morrow";

/// File seeded into the in-memory filesystem for `wordcount.morrow`. The
/// native CLI reads `examples/words.txt` from the repository.
const WORDS_TEXT: &str = include_str!("../../../examples/words.txt");

/// The most recent JSON result. WebAssembly is single-threaded here, and the
/// pointer is valid until the next run replaces the buffer.
static RESULT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Execution engine selected by the playground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Interpreter,
    Vm,
    Native,
}

impl Engine {
    fn from_id(id: u32) -> Option<Self> {
        match id {
            0 => Some(Engine::Interpreter),
            1 => Some(Engine::Vm),
            2 => Some(Engine::Native),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Engine::Interpreter => "interpreter",
            Engine::Vm => "vm",
            Engine::Native => "native",
        }
    }
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

fn json_string(text: &str) -> String {
    format!("\"{}\"", json_escape(text))
}

fn set_result(value: &str) {
    if let Ok(mut slot) = RESULT.lock() {
        slot.clear();
        slot.extend_from_slice(value.as_bytes());
    }
}

fn tests_json(outcomes: &[TestOutcome]) -> String {
    outcomes
        .iter()
        .map(|outcome| {
            format!(
                "{{\"name\":{},\"passed\":{},\"message\":{},\"stdout\":{}}}",
                json_string(&outcome.name),
                outcome.passed,
                match &outcome.message {
                    Some(message) => json_string(message),
                    None => "null".to_string(),
                },
                json_string(&outcome.stdout)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn diagnostics_json(diagnostics: &str, mode: &str, engine: Engine) -> String {
    format!(
        "{{\"ok\":false,\"mode\":{},\"engine\":{},\"stdout\":\"\",\"stderr\":\"\",\"exit_code\":1,\"tests\":[],\"diagnostics\":{}}}",
        json_string(mode),
        json_string(engine.name()),
        json_string(diagnostics)
    )
}

fn error_json(mode: &str, engine: Engine, message: &str) -> String {
    format!(
        "{{\"ok\":false,\"mode\":{},\"engine\":{},\"stdout\":\"\",\"stderr\":{},\"exit_code\":1,\"tests\":[],\"diagnostics\":\"\"}}",
        json_string(mode),
        json_string(engine.name()),
        json_string(message)
    )
}

fn run_result_json(engine: Engine, stdout: &str, stderr: &str, exit_code: i32) -> String {
    format!(
        "{{\"ok\":{ok},\"mode\":\"run\",\"engine\":{engine},\"stdout\":{stdout},\"stderr\":{stderr},\"exit_code\":{exit_code},\"tests\":[],\"diagnostics\":\"\"}}",
        ok = exit_code == 0,
        engine = json_string(engine.name()),
        stdout = json_string(stdout),
        stderr = json_string(stderr),
    )
}

fn test_result_json(engine: Engine, outcomes: &[TestOutcome]) -> String {
    let failed = outcomes.iter().filter(|outcome| !outcome.passed).count();
    let ok = failed == 0;
    let exit_code = if ok { 0 } else { 1 };
    format!(
        "{{\"ok\":{ok},\"mode\":\"test\",\"engine\":{engine},\"stdout\":\"\",\"stderr\":\"\",\"exit_code\":{exit_code},\"tests\":[{}],\"diagnostics\":\"\"}}",
        tests_json(outcomes),
        engine = json_string(engine.name()),
    )
}

fn native_result_json(c_source: &str) -> String {
    format!(
        "{{\"ok\":true,\"mode\":\"native\",\"engine\":\"native\",\"stdout\":\"\",\"stderr\":\"\",\"exit_code\":0,\"tests\":[],\"diagnostics\":\"\",\"c_source\":{}}}",
        json_string(c_source)
    )
}

fn run_source(source: &str, engine: Engine, stdin: &str) {
    // Give every run a clean virtual filesystem with the example data the
    // browser build ships. Native builds use the real working directory.
    #[cfg(target_arch = "wasm32")]
    morrow_interpreter::reset_virtual_files(&[("examples/words.txt", WORDS_TEXT)]);

    let parsed = parse_program(source);
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let checked = if parse_failed {
        CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
            conversions: HashMap::new(),
            resolved_imports: morrow_semantics::ResolvedImports::default(),
        }
    } else {
        check(&parsed.program)
    };
    diagnostics.extend(checked.diagnostics);
    if has_errors(&diagnostics) {
        let rendered = render_all(SOURCE_NAME, source, &diagnostics);
        set_result(&diagnostics_json(&rendered, "check", engine));
        return;
    }

    if engine == Engine::Native {
        match generate_c(&parsed.program, &checked.types) {
            Ok(c_source) => set_result(&native_result_json(&c_source)),
            Err(NativeError::Diagnostics(native_diagnostics)) => {
                let rendered = render_all(SOURCE_NAME, source, &native_diagnostics);
                set_result(&diagnostics_json(&rendered, "native", engine));
            }
            Err(error) => set_result(&error_json("native", engine, &error.to_string())),
        }
        return;
    }

    let has_main =
        parsed.program.items.iter().any(
            |item| matches!(&item.kind, ItemKind::Function(function) if function.name == "main"),
        );
    let has_tests = parsed.program.items.iter().any(|item| {
        matches!(&item.kind, ItemKind::Function(_))
            && item.attributes.iter().any(|attribute| attribute.is("test"))
    });

    if has_main {
        let assets = vec![Asset {
            name: "words.txt".to_string(),
            bytes: WORDS_TEXT.as_bytes().to_vec(),
        }];
        if engine == Engine::Vm {
            let module = Module::new(
                SOURCE_NAME,
                source.len(),
                parsed.program,
                checked.types,
                checked.conversions,
                assets,
            );
            let image = match encode(&module) {
                Ok(image) => image,
                Err(error) => {
                    set_result(&error_json(
                        "vm",
                        engine,
                        &format!("cannot encode bytecode: {error}"),
                    ));
                    return;
                }
            };
            let decoded = match load_bytecode(&image) {
                Ok(module) => module,
                Err(error) => {
                    set_result(&error_json(
                        "vm",
                        engine,
                        &format!("cannot load bytecode: {error}"),
                    ));
                    return;
                }
            };
            let result = morrow_vm::run_module_with_stdin(&decoded, Vec::new(), stdin.to_string());
            set_result(&run_result_json(
                engine,
                &result.stdout,
                &result.stderr,
                result.exit_code,
            ));
        } else {
            let assets = assets
                .into_iter()
                .map(|asset| (asset.name, asset.bytes))
                .collect();
            let result = run_with_stdin_and_conversions(
                &parsed.program,
                &checked.types,
                &checked.conversions,
                Vec::new(),
                assets,
                stdin.to_string(),
            );
            set_result(&run_result_json(
                engine,
                &result.stdout,
                &result.stderr,
                result.exit_code,
            ));
        }
    } else if has_tests {
        let outcomes = if engine == Engine::Vm {
            let module = Module::new(
                SOURCE_NAME,
                source.len(),
                parsed.program,
                checked.types,
                checked.conversions,
                Vec::new(),
            );
            let image = match encode(&module) {
                Ok(image) => image,
                Err(error) => {
                    set_result(&error_json(
                        "vm",
                        engine,
                        &format!("cannot encode bytecode: {error}"),
                    ));
                    return;
                }
            };
            let decoded = match load_bytecode(&image) {
                Ok(module) => module,
                Err(error) => {
                    set_result(&error_json(
                        "vm",
                        engine,
                        &format!("cannot load bytecode: {error}"),
                    ));
                    return;
                }
            };
            let types = decoded
                .types
                .iter()
                .map(|(offset, ty)| (*offset as usize, ty.clone()))
                .collect();
            let conversions = decoded
                .conversions
                .iter()
                .map(|((start, end), ty)| ((*start as usize, *end as usize), ty.clone()))
                .collect();
            run_tests_with_conversions(&decoded.program, &types, &conversions)
        } else {
            run_tests_with_conversions(&parsed.program, &checked.types, &checked.conversions)
        };
        set_result(&test_result_json(engine, &outcomes));
    } else {
        let rendered = format!("{SOURCE_NAME}:1:1: error[T001]: this program has no `fn main()`\n");
        set_result(&diagnostics_json(&rendered, "check", engine));
    }
}

fn decode_text(ptr: *const u8, len: usize) -> Option<String> {
    if len == 0 {
        return Some(String::new());
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).ok().map(str::to_string)
}

fn run_encoded_with_input(ptr: *const u8, len: usize, engine: Engine, stdin: &str) {
    let Some(source) = decode_text(ptr, len) else {
        set_result(&diagnostics_json(
            &format!("{SOURCE_NAME}:1:1: error[W0001]: source is not valid UTF-8\n"),
            "check",
            engine,
        ));
        return;
    };
    run_source(&source, engine, stdin);
}

fn run_encoded(ptr: *const u8, len: usize, engine: Engine) {
    run_encoded_with_input(ptr, len, engine, "");
}

/// Allocate a zeroed source buffer in WebAssembly linear memory.
#[no_mangle]
pub extern "C" fn morrow_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::NonNull::<u8>::dangling().as_ptr();
    }
    let data = vec![0u8; len].into_boxed_slice();
    Box::into_raw(data) as *mut u8
}

/// Release a buffer returned by `morrow_alloc`.
///
/// # Safety
/// `ptr` must come from `morrow_alloc(len)` and must not be used after this
/// call.
#[no_mangle]
pub unsafe extern "C" fn morrow_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let slice = std::ptr::slice_from_raw_parts_mut(ptr, len);
    drop(Box::from_raw(slice));
}

/// Parse, check and run (or test) a Morrow program with the interpreter.
///
/// The source bytes at `ptr..ptr+len` stay owned by the caller. The JSON
/// result is stored in the module and exposed by `morrow_result_ptr` and
/// `morrow_result_len`.
///
/// # Safety
/// When `len` is not zero, `ptr` must point to `len` readable bytes that stay
/// valid for the call.
#[no_mangle]
pub unsafe extern "C" fn morrow_run(ptr: *const u8, len: usize) {
    run_encoded(ptr, len, Engine::Interpreter);
}

/// Parse, check and run a Morrow program with an explicit engine:
/// 0 = interpreter, 1 = bytecode VM, 2 = native C generator.
///
/// # Safety
/// When `len` is not zero, `ptr` must point to `len` readable bytes that stay
/// valid for the call.
#[no_mangle]
pub unsafe extern "C" fn morrow_run_engine(ptr: *const u8, len: usize, engine: u32) {
    let engine = Engine::from_id(engine).unwrap_or(Engine::Interpreter);
    run_encoded(ptr, len, engine);
}

/// Parse, check and run a Morrow program with an explicit engine and a
/// standard input buffer. `input_ptr..input_ptr+input_len` is UTF-8 text.
///
/// # Safety
/// When either length is not zero, its pointer must point to that many
/// readable bytes that stay valid for the call.
#[no_mangle]
pub unsafe extern "C" fn morrow_run_engine_with_input(
    ptr: *const u8,
    len: usize,
    engine: u32,
    input_ptr: *const u8,
    input_len: usize,
) {
    let engine = Engine::from_id(engine).unwrap_or(Engine::Interpreter);
    let Some(stdin) = decode_text(input_ptr, input_len) else {
        set_result(&diagnostics_json(
            &format!("{SOURCE_NAME}:1:1: error[W0001]: standard input is not valid UTF-8\n"),
            "check",
            engine,
        ));
        return;
    };
    run_encoded_with_input(ptr, len, engine, &stdin);
}

/// Start of the JSON result from the most recent run.
#[no_mangle]
pub extern "C" fn morrow_result_ptr() -> *const u8 {
    match RESULT.lock() {
        Ok(slot) => slot.as_ptr(),
        Err(_) => std::ptr::null(),
    }
}

/// Length in bytes of the JSON result from the most recent run.
#[no_mangle]
pub extern "C" fn morrow_result_len() -> usize {
    match RESULT.lock() {
        Ok(slot) => slot.len(),
        Err(_) => 0,
    }
}
