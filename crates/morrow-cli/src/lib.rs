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
    analyze_with_options(source, true)
}

/// Analyze a library module: no `main` is required, but all public and private
/// declarations are checked exactly like an executable.
pub fn analyze_library(source: &str) -> Analysis {
    analyze_with_options(source, false)
}

fn analyze_with_options(source: &str, require_main: bool) -> Analysis {
    let parsed = parse_program(source);
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let checked = if parse_failed {
        morrow_semantics::CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
        }
    } else if require_main {
        check(&parsed.program)
    } else {
        morrow_semantics::check_library(&parsed.program)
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
    if Path::new("src/lib.morrow").exists() {
        return Ok("src/lib.morrow".to_string());
    }
    if Path::new("lib.morrow").exists() {
        return Ok("lib.morrow".to_string());
    }
    Err("no input file; pass a `.morrow` file, or run `morrow new NAME`".to_string())
}

pub fn project_template(name: &str) -> String {
    project_template_for(name, "application")
}

pub fn project_template_for(name: &str, kind: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"{}\"\nkind = \"{kind}\"\n\n[dependencies]\n",
        env!("CARGO_PKG_VERSION")
    )
}

pub const HELLO_TEMPLATE: &str = "fn main() {\n    print(\"Hello from Morrow!\")\n}\n";

pub const LIBRARY_TEMPLATE: &str = "/**\n * Add a public function here.\n * @param {Int} a - First number.\n * @param {Int} b - Second number.\n * @returns {Int} The sum.\n */\npub fn add(a: Int, b: Int) -> Int = a + b\n";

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

// ---------------------------------------------------------------------------
// Build images and fused executables
// ---------------------------------------------------------------------------

use std::io::{Read, Seek, SeekFrom};

pub use morrow_bytecode::FUSED_FOOTER_LEN;
use morrow_bytecode::{embedded_payload, encode, Asset, Module, FUSED_MAGIC};

/// Encode a checked program as a portable bytecode image.
pub fn bytecode_image(
    source_name: &str,
    source_len: usize,
    program: &Program,
    types: &HashMap<usize, Ty>,
    assets: Vec<Asset>,
) -> Result<Vec<u8>, String> {
    let module = Module::new(
        source_name,
        source_len,
        program.clone(),
        types.clone(),
        assets,
    );
    encode(&module).map_err(|error| error.to_string())
}

/// Read a payload from a fused executable, without reading the whole file unless
/// the footer is present.
pub fn fused_payload(path: &Path) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    if length < FUSED_FOOTER_LEN as u64 {
        return None;
    }
    file.seek(SeekFrom::Start(length - FUSED_FOOTER_LEN as u64))
        .ok()?;
    let mut footer = [0u8; FUSED_FOOTER_LEN];
    file.read_exact(&mut footer).ok()?;
    if footer[24..40] != FUSED_MAGIC {
        return None;
    }
    let payload_length = u64::from_le_bytes(footer[0..8].try_into().ok()?) as usize;
    if payload_length == 0 || payload_length > length as usize {
        return None;
    }
    let mut bytes = vec![0u8; length as usize];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    embedded_payload(&bytes).map(|payload| payload.to_vec())
}

/// The payload appended to the running executable, when it was built as a
/// fused Morrow application.
pub fn current_fused_payload() -> Option<Vec<u8>> {
    let path = std::env::current_exe().ok()?;
    fused_payload(&path)
}

/// Whether the running executable carries a fused footer. A footer with a bad
/// length, checksum or payload is still a fused binary: the CLI must report a
/// corrupt application instead of pretending to be the compiler.
pub fn current_executable_has_fused_footer() -> bool {
    let Ok(path) = std::env::current_exe() else {
        return false;
    };
    has_fused_footer(&path)
}

/// Whether a file ends with the fused footer magic. This does not validate the
/// payload.
pub fn has_fused_footer(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
        return false;
    };
    if length < FUSED_FOOTER_LEN as u64 {
        return false;
    }
    if file
        .seek(SeekFrom::Start(length - FUSED_FOOTER_LEN as u64))
        .is_err()
    {
        return false;
    }
    let mut footer = [0u8; FUSED_FOOTER_LEN];
    if file.read_exact(&mut footer).is_err() {
        return false;
    }
    footer[24..40] == FUSED_MAGIC
}

/// Build a fused image from the running executable. The copied executable is
/// already the VM host; the payload carries the checked program and assets.
pub fn fuse_current_executable(payload: &[u8]) -> Result<Vec<u8>, String> {
    let path = std::env::current_exe().map_err(|error| error.to_string())?;
    let image = std::fs::read(&path)
        .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    if embedded_payload(&image).is_some() {
        return Err("the running executable already contains a Morrow payload".into());
    }
    Ok(morrow_bytecode::fuse(&image, payload))
}

/// Collect assets from explicit files and directories. Directory names stay
/// relative to their root, so `assets.readText("config/app.txt")` is stable.
pub fn collect_assets(files: &[String], directories: &[String]) -> Result<Vec<Asset>, String> {
    let mut assets = Vec::new();
    for file in files {
        let path = Path::new(file);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .ok_or_else(|| format!("`{file}` has no file name"))?;
        let bytes =
            std::fs::read(path).map_err(|error| format!("cannot read asset `{file}`: {error}"))?;
        assets.push(Asset { name, bytes });
    }
    for directory in directories {
        let root = Path::new(directory);
        if !root.is_dir() {
            return Err(format!("`{directory}` is not a directory"));
        }
        collect_directory(root, root, &mut assets)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for asset in &assets {
        if !seen.insert(asset.name.clone()) {
            return Err(format!(
                "asset name `{}` appears twice; give each asset a unique name",
                asset.name
            ));
        }
    }
    Ok(assets)
}

fn collect_directory(root: &Path, directory: &Path, assets: &mut Vec<Asset>) -> Result<(), String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if metadata.is_dir() {
            collect_directory(root, &path, assets)?;
        } else if metadata.is_file() {
            let name = path
                .strip_prefix(root)
                .map_err(|_| format!("`{}` is outside `{}`", path.display(), root.display()))?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("cannot read asset `{}`: {error}", path.display()))?;
            assets.push(Asset { name, bytes });
        }
    }
    Ok(())
}

/// Write a file and make it executable on Unix.
pub fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes)
        .map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(path, permissions)
            .map_err(|error| format!("cannot mark `{}` executable: {error}", path.display()))?;
    }
    Ok(())
}

/// Human-readable byte size for build messages.
pub fn human_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}
