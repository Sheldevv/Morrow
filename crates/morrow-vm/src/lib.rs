//! The Morrow Virtual Machine.
//!
//! The VM loads a versioned bytecode image, validates it, and executes it with
//! the reference runtime. It never reads source text and never repeats type
//! checking. The same engine is embedded in fused executables, so a program
//! behaves the same whether it is interpreted, loaded by `morrow vm`, or shipped
//! as one file.
//!
//! The VM is deliberately small: decode, verify compatibility, verify integrity,
//! run. Resource limits (steps, call depth, range size) come from the shared
//! runtime and are documented in `spec/10-runtime.md`.

use morrow_bytecode::decode;
pub use morrow_bytecode::{BytecodeError, Module};
use morrow_interpreter::{
    run_with_modules_and_assets, run_with_modules_stdin_and_conversions, RunResult, RuntimeModule,
};

#[derive(Clone, Debug)]
pub enum VmError {
    Io(String),
    Bytecode(BytecodeError),
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VmError::Io(message) => write!(f, "{message}"),
            VmError::Bytecode(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for VmError {}

impl From<BytecodeError> for VmError {
    fn from(error: BytecodeError) -> Self {
        VmError::Bytecode(error)
    }
}

/// Load and validate one image.
pub fn load(image: &[u8]) -> Result<Module, VmError> {
    Ok(decode(image)?)
}

/// Execute one image with program arguments.
pub fn run_image(image: &[u8], args: Vec<String>) -> Result<RunResult, VmError> {
    let module = load(image)?;
    Ok(run_module(&module, args))
}

fn runtime_modules(module: &Module) -> Vec<RuntimeModule> {
    module
        .modules
        .iter()
        .map(|embedded| RuntimeModule {
            names: embedded.names.clone(),
            program: embedded.program.clone(),
            types: embedded
                .types
                .iter()
                .map(|(offset, ty)| (*offset as usize, ty.clone()))
                .collect(),
            conversions: embedded
                .conversions
                .iter()
                .map(|((start, end), ty)| ((*start as usize, *end as usize), ty.clone()))
                .collect(),
        })
        .collect()
}

/// Execute an already-validated module.
pub fn run_module(module: &Module, args: Vec<String>) -> RunResult {
    let assets = module
        .assets
        .iter()
        .map(|asset| (asset.name.clone(), asset.bytes.clone()))
        .collect();
    let types = module
        .types
        .iter()
        .map(|(offset, ty)| (*offset as usize, ty.clone()))
        .collect();
    let conversions = module
        .conversions
        .iter()
        .map(|((start, end), ty)| ((*start as usize, *end as usize), ty.clone()))
        .collect();
    run_with_modules_and_assets(
        &module.program,
        &types,
        &conversions,
        runtime_modules(module),
        args,
        assets,
    )
}

/// Execute an already-validated module with a fixed standard input buffer.
/// Output is captured in `RunResult`; used by the WebAssembly playground.
pub fn run_module_with_stdin(module: &Module, args: Vec<String>, stdin: String) -> RunResult {
    let assets = module
        .assets
        .iter()
        .map(|asset| (asset.name.clone(), asset.bytes.clone()))
        .collect();
    let types = module
        .types
        .iter()
        .map(|(offset, ty)| (*offset as usize, ty.clone()))
        .collect();
    let conversions = module
        .conversions
        .iter()
        .map(|((start, end), ty)| ((*start as usize, *end as usize), ty.clone()))
        .collect();
    run_with_modules_stdin_and_conversions(
        &module.program,
        &types,
        &conversions,
        runtime_modules(module),
        args,
        assets,
        stdin,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use morrow_bytecode::{encode, Asset};
    use morrow_semantics::check;
    use morrow_syntax::parse_program;

    fn image(source: &str, assets: Vec<Asset>) -> Vec<u8> {
        let parsed = parse_program(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check(&parsed.program);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let module = Module::new(
            "test.morrow",
            source.len(),
            parsed.program,
            checked.types,
            checked.conversions,
            assets,
        );
        encode(&module).expect("encode")
    }

    #[test]
    fn vm_runs_a_program_and_reads_arguments() {
        let image = image(
            "fn main(args: Args) {\n    print(\"n {args.len()}\")\n}\n",
            Vec::new(),
        );
        let result = run_image(&image, vec!["a".into(), "b".into()]).expect("run");
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.stdout, "n 2\n");
    }

    #[test]
    fn vm_reads_only_embedded_assets() {
        let image = image(
            "fn main(assets: Assets) throws IOError {\n    let text = assets.readText(\"hello.txt\")?\n    print(text.trim())\n    print(assets.exists(\"missing.txt\"))\n}\n",
            vec![Asset {
                name: "hello.txt".into(),
                bytes: b"from the image\n".to_vec(),
            }],
        );
        let result = run_image(&image, Vec::new()).expect("run");
        assert_eq!(result.exit_code, 0);
        assert_eq!(result.stdout, "from the image\nfalse\n");
    }

    #[test]
    fn vm_rejects_a_future_format_version() {
        let mut image = image("fn main() {}\n", Vec::new());
        image[8] = 2;
        assert!(matches!(
            run_image(&image, Vec::new()),
            Err(VmError::Bytecode(BytecodeError::UnsupportedVersion { .. }))
        ));
    }

    #[test]
    fn vm_reads_standard_input_from_a_buffer() {
        let image = image(
            "use std.io\nfn main() {\n    let name: Text = input(\"Name: \")\n    print(\"Hello, {name}!\")\n}\n",
            Vec::new(),
        );
        let module = load(&image).expect("load");
        let result = run_module_with_stdin(&module, Vec::new(), "Ada\r\n".into());
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(result.stdout, "Name: Hello, Ada!\n");
    }

    #[test]
    fn vm_input_at_eof_panics_with_exit_101() {
        let image = image(
            "fn main() {\n    let line = readLine()\n    print(line.isNone())\n    let name = input(\"\")\n    print(name)\n}\n",
            Vec::new(),
        );
        let module = load(&image).expect("load");
        let result = run_module_with_stdin(&module, Vec::new(), String::new());
        assert_eq!(result.exit_code, 101);
        assert!(
            result.stderr.contains("input: unexpected end of input"),
            "{}",
            result.stderr
        );
        assert_eq!(result.stdout, "true\n");
    }
}
