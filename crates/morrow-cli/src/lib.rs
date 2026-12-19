//! Shared driver for the `morrow` command.
//!
//! The library keeps the pipeline in one place so integration tests exercise
//! exactly what the binary does: parse, check, then interpret.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use morrow_diagnostics::{has_errors, render_all, Diagnostic};
use morrow_interpreter::{run, run_tests, RunResult, RuntimeModule, TestOutcome};
use morrow_semantics::{CheckConfig, ModuleApi, ResolvedImports, Ty};
use morrow_syntax::{parse_program, LeniencyConfig, Program};

pub mod runtime;

pub struct RelatedFileDiagnostics {
    pub path: String,
    pub source: String,
    pub diagnostics: Vec<Diagnostic>,
}

pub struct Analysis {
    pub program: Program,
    pub types: HashMap<usize, Ty>,
    pub conversions: HashMap<(usize, usize), Ty>,
    pub diagnostics: Vec<Diagnostic>,
    pub resolved_imports: ResolvedImports,
    pub related: Vec<RelatedFileDiagnostics>,
}

impl Analysis {
    pub fn has_errors(&self) -> bool {
        has_errors(&self.diagnostics)
            || self
                .related
                .iter()
                .any(|file| has_errors(&file.diagnostics))
    }

    pub fn render(&self, path: &str, source: &str) -> String {
        let mut output = render_all(path, source, &self.diagnostics);
        for file in &self.related {
            if !file.diagnostics.is_empty() {
                output.push_str(&render_all(&file.path, &file.source, &file.diagnostics));
            }
        }
        output
    }
}

pub fn analyze(source: &str) -> Analysis {
    analyze_with_options(
        source,
        true,
        LeniencyConfig::default(),
        &[],
        CheckConfig::default(),
    )
}

/// Analyze a library module: no `main` is required, but all public and private
/// declarations are checked exactly like an executable.
pub fn analyze_library(source: &str) -> Analysis {
    analyze_with_options(
        source,
        false,
        LeniencyConfig::default(),
        &[],
        CheckConfig::default(),
    )
}

/// Analyze with the project's `[syntax]` leniency configuration as the base
/// default. File, declaration, block and statement attributes override it.
pub fn analyze_with_leniency(source: &str, require_main: bool, config: LeniencyConfig) -> Analysis {
    analyze_with_modules(source, require_main, config, &[])
}

/// Analyze a program with imported library modules available to `use`.
pub fn analyze_with_modules(
    source: &str,
    require_main: bool,
    config: LeniencyConfig,
    modules: &[ModuleApi],
) -> Analysis {
    analyze_with_options(
        source,
        require_main,
        config,
        modules,
        CheckConfig::default(),
    )
}

/// Analyze a file with project OOP mode, logical package context and modules.
pub fn analyze_with_check_config(
    source: &str,
    require_main: bool,
    config: LeniencyConfig,
    modules: &[ModuleApi],
    check_config: CheckConfig,
) -> Analysis {
    analyze_with_options(source, require_main, config, modules, check_config)
}

fn analyze_with_options(
    source: &str,
    require_main: bool,
    config: LeniencyConfig,
    modules: &[ModuleApi],
    check_config: CheckConfig,
) -> Analysis {
    let mut parsed = parse_program(source);
    parsed.program.default_leniency = config;
    let mut diagnostics = parsed.diagnostics;
    let parse_failed = has_errors(&diagnostics);
    let checked = if parse_failed {
        morrow_semantics::CheckResult {
            diagnostics: Vec::new(),
            types: HashMap::new(),
            conversions: HashMap::new(),
            resolved_imports: ResolvedImports::default(),
        }
    } else if require_main {
        morrow_semantics::check_with_config(&parsed.program, modules, check_config)
    } else {
        morrow_semantics::check_library_with_config(&parsed.program, modules, check_config)
    };
    diagnostics.extend(checked.diagnostics);
    Analysis {
        program: parsed.program,
        types: checked.types,
        conversions: checked.conversions,
        diagnostics,
        resolved_imports: checked.resolved_imports,
        related: Vec::new(),
    }
}

pub fn execute(program: &Program, types: &HashMap<usize, Ty>, args: Vec<String>) -> RunResult {
    run(program, types, args)
}

pub fn execute_with_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    args: Vec<String>,
) -> RunResult {
    morrow_interpreter::run_with_conversions(program, types, conversions, args)
}

pub fn execute_tests(program: &Program, types: &HashMap<usize, Ty>) -> Vec<TestOutcome> {
    run_tests(program, types)
}

pub fn execute_tests_with_conversions(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
) -> Vec<TestOutcome> {
    morrow_interpreter::run_tests_with_conversions(program, types, conversions)
}

/// Run a checked program with imported library modules available to `use`.
pub fn execute_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
    args: Vec<String>,
) -> RunResult {
    morrow_interpreter::run_with_modules(program, types, conversions, modules, args)
}

/// Run `@test` functions with imported library modules available to `use`.
pub fn execute_tests_with_modules(
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    modules: Vec<RuntimeModule>,
) -> Vec<TestOutcome> {
    morrow_interpreter::run_tests_with_modules(program, types, conversions, modules)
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
use morrow_bytecode::{embedded_payload, encode, Asset, BytecodeModule, Module, FUSED_MAGIC};

/// Encode a checked program as a portable bytecode image.
pub fn bytecode_image(
    source_name: &str,
    source_len: usize,
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    assets: Vec<Asset>,
) -> Result<Vec<u8>, String> {
    bytecode_image_with_modules(
        source_name,
        source_len,
        program,
        types,
        conversions,
        assets,
        Vec::new(),
    )
}

/// Encode a checked program and its imported library modules as a portable
/// bytecode image.
pub fn bytecode_image_with_modules(
    source_name: &str,
    source_len: usize,
    program: &Program,
    types: &HashMap<usize, Ty>,
    conversions: &HashMap<(usize, usize), Ty>,
    assets: Vec<Asset>,
    modules: Vec<BytecodeModule>,
) -> Result<Vec<u8>, String> {
    let module = Module::new(
        source_name,
        source_len,
        program.clone(),
        types.clone(),
        conversions.clone(),
        assets,
    )
    .with_modules(modules);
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

/// Marker held in the host executable's read-only data. A fused build rewrites
/// it in the copy it ships, so a program whose payload was removed (by `strip`,
/// `upx`, or any tool that rewrites the file from its sections) can report the
/// loss instead of starting the compiler CLI.
const FUSED_HOST_IDLE: [u8; 16] = *b"MORROW-FUSE-IDLE";
const FUSED_HOST_MARK: [u8; 16] = *b"MORROW-FUSE-HOST";

// `mut` and a volatile read keep the marker a real load: the shipped copy holds
// bytes that differ from this initial value.
static mut FUSED_HOST_BINDING: [u8; 16] = FUSED_HOST_IDLE;

/// Whether this executable was prepared as a fused host.
pub fn fused_host_marked() -> bool {
    let pointer = std::ptr::addr_of!(FUSED_HOST_BINDING) as *const [u8; 16];
    let marker = unsafe { std::ptr::read_volatile(pointer) };
    marker == FUSED_HOST_MARK
}

/// Build a fused image from the running executable. The copied executable is
/// already the VM host; the payload carries the checked program and assets.
pub fn fuse_current_executable(payload: &[u8]) -> Result<Vec<u8>, String> {
    let path = std::env::current_exe().map_err(|error| error.to_string())?;
    fuse_executable(&path, payload)
}

/// Copy `host`, drop its debug information, mark it and append the payload.
///
/// The strip happens *before* the payload is appended. `strip` and `upx`
/// rewrite an executable from its sections and discard trailing data, so
/// stripping a finished fused program silently deletes the program. Stripping
/// the host first gives the size of a stripped build (a debug `morrow` is about
/// 50 MiB; its stripped copy is about 7 MiB) with the payload kept.
pub fn fuse_executable(host: &Path, payload: &[u8]) -> Result<Vec<u8>, String> {
    let image = std::fs::read(host)
        .map_err(|error| format!("cannot read `{}`: {error}", host.display()))?;
    if embedded_payload(&image).is_some() {
        return Err(format!(
            "`{}` already contains a Morrow payload; build the fused program from the compiler, not from a program",
            host.display()
        ));
    }
    let mut image = strip_debug_info(&image).unwrap_or(image);
    mark_fused_host(&mut image);
    Ok(morrow_bytecode::fuse(&image, payload))
}

/// Fuse a validated bytecode payload with a prebuilt MorrowVM runtime.
///
/// Foreign runtime executables are never executed and never passed to the
/// host `strip`: only the host target's runtime may be stripped before the
/// payload is appended. The cached runtime itself is not modified.
pub fn fuse_runtime_executable(
    runtime: &Path,
    target_id: &str,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    morrow_bytecode::decode(payload)
        .map_err(|error| format!("bytecode image is not compatible with MorrowVM: {error}"))?;
    let image = std::fs::read(runtime)
        .map_err(|error| format!("cannot read runtime `{}`: {error}", runtime.display()))?;
    if embedded_payload(&image).is_some() {
        return Err(format!(
            "runtime `{}` already contains a fused payload",
            runtime.display()
        ));
    }
    if find_bytes(&image, &runtime::FUSED_HOST_IDLE).is_none() {
        return Err(format!(
            "runtime `{}` cannot host fused applications: missing the MorrowVM fused-host marker; use a v0.6.0 or newer runtime",
            runtime.display()
        ));
    }
    let mut image = if runtime::is_host_runtime_target(target_id) {
        strip_debug_info(&image).unwrap_or(image)
    } else {
        image
    };
    if find_bytes(&image, &runtime::FUSED_HOST_IDLE).is_none() {
        return Err(format!(
            "runtime `{}` lost its fused-host marker while being stripped; refusing to build an unusable executable",
            runtime.display()
        ));
    }
    mark_fused_host(&mut image);
    Ok(morrow_bytecode::fuse(&image, payload))
}

/// Fuse a validated bytecode payload with a prebuilt MorrowVM runtime for the
/// distinct `--fused-vm` execution model. The runtime must carry the v0.6.2
/// VM-fusion marker, which guarantees that embedded native-library manifests
/// and the runtime FFI loader are present. No native compiler is invoked.
pub fn fuse_runtime_executable_vm(
    runtime: &Path,
    target_id: &str,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    morrow_bytecode::decode(payload)
        .map_err(|error| format!("bytecode image is not compatible with MorrowVM: {error}"))?;
    let image = std::fs::read(runtime)
        .map_err(|error| format!("cannot read runtime `{}`: {error}", runtime.display()))?;
    if embedded_payload(&image).is_some() {
        return Err(format!(
            "runtime `{}` already contains a fused payload",
            runtime.display()
        ));
    }
    if find_bytes(&image, &runtime::FUSED_HOST_IDLE).is_none() {
        return Err(format!(
            "runtime `{}` cannot host fused applications: missing the MorrowVM fused-host marker; use a v0.6.0 or newer runtime",
            runtime.display()
        ));
    }
    if find_bytes(&image, &runtime::FUSED_VM_RUNTIME_MARKER).is_none() {
        return Err(format!(
            "runtime `{}` cannot host VM-fused payloads: missing the MorrowVM VM-fusion marker; use a v0.6.2 or newer runtime (or pass a compatible --runtime-tag)",
            runtime.display()
        ));
    }
    let mut image = if runtime::is_host_runtime_target(target_id) {
        strip_debug_info(&image).unwrap_or(image)
    } else {
        image
    };
    if find_bytes(&image, &runtime::FUSED_HOST_IDLE).is_none()
        || find_bytes(&image, &runtime::FUSED_VM_RUNTIME_MARKER).is_none()
    {
        return Err(format!(
            "runtime `{}` lost a fusion marker while being stripped; refusing to build an unusable executable",
            runtime.display()
        ));
    }
    mark_fused_host(&mut image);
    Ok(morrow_bytecode::fuse(&image, payload))
}

/// Remove debug information and symbols with the platform's `strip`. Best
/// effort: when the tool is missing or declines, the host is used unchanged.
fn strip_debug_info(image: &[u8]) -> Option<Vec<u8>> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("morrow-fuse-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&directory).ok()?;
    let staging = directory.join("host");
    let result = strip_in_place(image, &staging);
    let _ = std::fs::remove_dir_all(&directory);
    result
}

fn strip_in_place(image: &[u8], staging: &Path) -> Option<Vec<u8>> {
    std::fs::write(staging, image).ok()?;
    let status = std::process::Command::new("strip")
        .arg(staging)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    let stripped = std::fs::read(staging).ok()?;
    // An unchanged or larger file means there was nothing to remove.
    if stripped.len() >= image.len() {
        return None;
    }
    Some(stripped)
}

/// Replace every idle marker in the copy, including any copy left in debug
/// information when the host could not be stripped.
fn mark_fused_host(image: &mut [u8]) {
    let mut index = 0;
    while let Some(found) = find_bytes(&image[index..], &FUSED_HOST_IDLE) {
        let start = index + found;
        image[start..start + FUSED_HOST_IDLE.len()].copy_from_slice(&FUSED_HOST_MARK);
        index = start + FUSED_HOST_IDLE.len();
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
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

/// Collect `--asset` and `--assets` inputs for a native build. Asset names
/// keep the relative path used at build time (for example `assets/bird.png`)
/// so the executable extracts them where the program expects to load them.
pub fn collect_native_assets(
    files: &[String],
    directories: &[String],
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let current = current.canonicalize().unwrap_or(current);
    let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
    for file in files {
        let path = Path::new(file);
        let bytes =
            std::fs::read(path).map_err(|error| format!("cannot read asset `{file}`: {error}"))?;
        let name = native_asset_name(path, &current, None)?;
        assets.push((name, bytes));
    }
    for directory in directories {
        let root = Path::new(directory);
        if !root.is_dir() {
            return Err(format!("`{directory}` is not a directory"));
        }
        let base = native_asset_name(root, &current, None)?;
        collect_native_directory(root, root, &base, &mut assets)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for (name, _) in &assets {
        if !seen.insert(name.clone()) {
            return Err(format!(
                "asset name `{name}` appears twice; give each asset a unique name"
            ));
        }
    }
    Ok(assets)
}

fn native_asset_name(path: &Path, current: &Path, inner: Option<&Path>) -> Result<String, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        current.join(path)
    };
    let resolved = absolute.canonicalize().unwrap_or(absolute);
    let relative = if let Ok(rel) = resolved.strip_prefix(current) {
        rel.to_string_lossy().replace('\\', "/")
    } else if inner.is_none() && path.is_file() {
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .ok_or_else(|| format!("`{}` has no file name", path.display()))?
    } else {
        let base = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .ok_or_else(|| format!("`{}` has no file name", path.display()))?;
        let inner = inner
            .map(|value| value.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if inner.is_empty() {
            base
        } else {
            format!("{base}/{inner}")
        }
    };
    let name = relative.trim_start_matches("./").to_string();
    if name.is_empty()
        || name.starts_with('/')
        || name
            .split('/')
            .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return Err(format!(
            "asset path `{}` is not a safe relative name",
            path.display()
        ));
    }
    Ok(name)
}

fn collect_native_directory(
    root: &Path,
    directory: &Path,
    base: &str,
    assets: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut entries = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read `{}`: {error}", directory.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if metadata.is_dir() {
            collect_native_directory(root, &path, base, assets)?;
        } else if metadata.is_file() {
            let inner = path
                .strip_prefix(root)
                .map_err(|_| format!("`{}` is outside `{}`", path.display(), root.display()))?;
            let inner = inner.to_string_lossy().replace('\\', "/");
            let name = format!("{base}/{inner}");
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("cannot read asset `{}`: {error}", path.display()))?;
            assets.push((name, bytes));
        }
    }
    Ok(())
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
