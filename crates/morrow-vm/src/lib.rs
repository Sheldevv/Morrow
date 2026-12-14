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
use morrow_interpreter::{run_with_assets, RunResult};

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
    run_with_assets(&module.program, &types, args, assets)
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
}
