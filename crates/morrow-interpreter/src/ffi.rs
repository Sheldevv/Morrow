//! Runtime native-library loader and FFI engine for VM-fused applications.
//!
//! A VM-fused executable embeds its target's shared libraries and a JSON
//! manifest as reserved MPK assets. This module extracts those assets into a
//! private temporary directory, loads the bundled libraries with the host OS
//! dynamic loader, and calls exported C functions from the interpreter.

use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Value;

pub const NATIVE_ASSET_PREFIX: &str = "__morrow_native/";
pub const NATIVE_MANIFEST_ASSET: &str = "__morrow_native/manifest.json";
pub const NATIVE_LIBRARY_PREFIX: &str = "__morrow_native/lib/";
pub const FFI_MANIFEST_VERSION: u32 = 2;

fn current_runtime_target() -> &'static str {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x86_64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-aarch64"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "windows", target_arch = "x86_64"),
    )))]
    {
        "unsupported"
    }
}

/// C ABI type of one FFI function parameter or return value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum FfiType {
    Void,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Bool,
    Char,
    Text,
    TextList,
    IntList32,
    IntList64,
    /// Opaque pointer or handle (`void *`, function pointer, unknown pointer).
    Pointer,
    /// C struct passed or returned by value (name indexes `FfiManifest::structs`).
    Struct {
        name: String,
    },
    /// Pointer to a C struct (name indexes `FfiManifest::structs`).
    StructPointer {
        name: String,
    },
    /// Fixed-size array embedded in a C struct field.
    Array {
        element: Box<FfiType>,
        length: usize,
    },
    Unsupported,
}

/// One field in a C struct layout.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FfiField {
    /// Morrow-facing (sanitized) field name.
    pub name: String,
    /// Byte offset inside the struct for the target ABI.
    pub offset: usize,
    pub ty: FfiType,
}

/// One resolved C struct layout for the target ABI.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FfiStruct {
    pub name: String,
    pub size: usize,
    pub align: usize,
    pub fields: Vec<FfiField>,
}

/// One callable C function embedded in a VM-fused payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FfiFunction {
    pub name: String,
    pub params: Vec<FfiType>,
    pub ret: FfiType,
}

/// Reserved JSON asset describing the bundled native libraries and their
/// exported C functions for one target.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FfiManifest {
    pub version: u32,
    /// Runtime target identifier this manifest was generated for.
    #[serde(default)]
    pub target: String,
    /// Reserved asset names (under `__morrow_native/lib/`) to extract and load.
    pub libraries: Vec<String>,
    pub functions: Vec<FfiFunction>,
    /// Resolved C struct layouts referenced by function signatures and fields.
    #[serde(default)]
    pub structs: Vec<FfiStruct>,
}

pub fn is_reserved_asset(name: &str) -> bool {
    name.starts_with(NATIVE_ASSET_PREFIX)
}

/// Extract embedded assets and load all bundled libraries. Returns `Ok(None)`
/// when the payload contains no native-library manifest.
pub(crate) fn prepare(assets: &[(String, Vec<u8>)]) -> Result<Option<FfiRuntime>, String> {
    let Some(manifest_bytes) = assets
        .iter()
        .find(|(name, _)| name == NATIVE_MANIFEST_ASSET)
        .map(|(_, bytes)| bytes)
    else {
        return Ok(None);
    };
    let manifest: FfiManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|error| format!("invalid embedded native-library manifest: {error}"))?;
    if manifest.version != FFI_MANIFEST_VERSION {
        return Err(format!(
            "embedded native-library manifest version {} is not supported by this MorrowVM runtime (expected {}); rebuild the application with a matching Morrow runtime",
            manifest.version, FFI_MANIFEST_VERSION
        ));
    }
    let runtime_target = current_runtime_target();
    if !manifest.target.is_empty() && manifest.target != runtime_target {
        return Err(format!(
            "embedded native-library manifest was built for target `{}` but this MorrowVM runtime is `{}`; rebuild the application for this target",
            manifest.target, runtime_target
        ));
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = assets;
        return Err("VM-fused C libraries are not available in the WebAssembly runtime".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let staging = create_staging_dir()?;
        let mut ffi = FfiRuntime {
            staging: staging.clone(),
            handles: Vec::new(),
            symbols: HashMap::new(),
            functions: manifest
                .functions
                .iter()
                .map(|function| (function.name.clone(), function.clone()))
                .collect(),
            structs: manifest
                .structs
                .iter()
                .map(|structure| (structure.name.clone(), structure.clone()))
                .collect(),
            library_names: Vec::new(),
        };
        let result = (|| -> Result<(), String> {
            for (name, bytes) in assets {
                if name == NATIVE_MANIFEST_ASSET {
                    continue;
                }
                let relative = if let Some(rest) = name.strip_prefix(NATIVE_LIBRARY_PREFIX) {
                    // Libraries live in one directory so sibling dependencies
                    // can be found by the OS dynamic loader.
                    format!("lib/{rest}")
                } else {
                    name.clone()
                };
                let path = safe_join(&staging, &relative)?;
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        format!(
                            "cannot create `{}` for embedded asset `{name}`: {error}",
                            parent.display()
                        )
                    })?;
                }
                std::fs::write(&path, bytes)
                    .map_err(|error| format!("cannot extract embedded asset `{name}`: {error}"))?;
            }
            let mut pending: Vec<(String, String, String)> = Vec::new();
            for asset in &manifest.libraries {
                let Some(relative) = asset.strip_prefix(NATIVE_LIBRARY_PREFIX) else {
                    return Err(format!(
                        "embedded native library asset `{asset}` must be under `{NATIVE_LIBRARY_PREFIX}`"
                    ));
                };
                if relative.is_empty() || relative.contains('/') || relative.contains('\\') {
                    return Err(format!(
                        "embedded native library asset `{asset}` has an invalid file name"
                    ));
                }
                let path = staging.join("lib").join(relative);
                if !path.is_file() {
                    return Err(format!(
                        "embedded native library `{relative}` is missing from the payload"
                    ));
                }
                pending.push((
                    relative.to_string(),
                    path.display().to_string(),
                    String::new(),
                ));
            }
            // Dependencies may sort after the libraries that need them. Retry
            // failed loads after each pass that made progress.
            for _pass in 0..=pending.len().min(4) {
                if pending.is_empty() {
                    break;
                }
                let mut failed = Vec::new();
                let mut progress = false;
                for (name, path, _) in pending {
                    match load_library(&path) {
                        Ok(handle) => {
                            ffi.handles.push(handle);
                            ffi.library_names.push(name);
                            progress = true;
                        }
                        Err(error) => failed.push((name, path, error)),
                    }
                }
                pending = failed;
                if !progress {
                    break;
                }
            }
            if let Some((name, _, error)) = pending.first() {
                return Err(format!(
                    "cannot load bundled native library `{name}` for {}-{}: {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    if error.is_empty() {
                        "dynamic loader rejected the library"
                    } else {
                        error.as_str()
                    }
                ));
            }
            Ok(())
        })();
        if let Err(error) = result {
            return Err(error);
        }
        Ok(Some(ffi))
    }
}

fn safe_join(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if relative.is_empty() || relative.starts_with('/') || relative.starts_with('\\') {
        return Err(format!("invalid embedded asset path `{relative}`"));
    }
    let mut path = root.to_path_buf();
    for part in relative.split(['/', '\\']) {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("invalid embedded asset path `{relative}`"));
        }
        path.push(part);
    }
    Ok(path)
}

fn create_staging_dir() -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    for attempt in 0..1000 {
        let path = base.join(format!("morrow-vm-{pid}-{stamp}-{attempt}"));
        match std::fs::create_dir(&path) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(format!(
                    "cannot create a private temporary directory for VM-fused assets: {error}"
                ))
            }
        }
    }
    Err("cannot create a unique temporary directory for VM-fused assets".to_string())
}

#[cfg(unix)]
fn load_library(path: &str) -> Result<*mut c_void, String> {
    let c_path = CString::new(path).map_err(|_| "library path contains a NUL byte".to_string())?;
    unsafe {
        clear_dl_error();
        let handle = dlopen(c_path.as_ptr(), RTLD_NOW | RTLD_LOCAL);
        if handle.is_null() {
            let message = dl_error_message();
            Err(if message.is_empty() {
                "dynamic loader rejected the library".to_string()
            } else {
                message
            })
        } else {
            Ok(handle)
        }
    }
}

#[cfg(windows)]
fn load_library(path: &str) -> Result<*mut c_void, String> {
    let c_path = CString::new(path).map_err(|_| "library path contains a NUL byte".to_string())?;
    unsafe {
        let handle = LoadLibraryA(c_path.as_ptr());
        if handle.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(handle)
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn load_library(_path: &str) -> Result<*mut c_void, String> {
    Err("dynamic library loading is not supported on this platform".to_string())
}

#[cfg(unix)]
unsafe fn resolve_symbol(handle: *mut c_void, name: &CStr) -> Option<usize> {
    clear_dl_error();
    let pointer = dlsym(handle, name.as_ptr());
    if pointer.is_null() {
        None
    } else {
        Some(pointer as usize)
    }
}

#[cfg(windows)]
unsafe fn resolve_symbol(handle: *mut c_void, name: &CStr) -> Option<usize> {
    let pointer = GetProcAddress(handle, name.as_ptr());
    if pointer.is_null() {
        None
    } else {
        Some(pointer as usize)
    }
}

#[cfg(not(any(unix, windows)))]
unsafe fn resolve_symbol(_handle: *mut c_void, _name: &CStr) -> Option<usize> {
    None
}

#[cfg(unix)]
fn unload_library(handle: *mut c_void) {
    unsafe {
        let _ = dlclose(handle);
    }
}

#[cfg(windows)]
fn unload_library(handle: *mut c_void) {
    unsafe {
        let _ = FreeLibrary(handle);
    }
}

#[cfg(not(any(unix, windows)))]
fn unload_library(_handle: *mut c_void) {}

#[cfg(unix)]
fn clear_dl_error() {
    unsafe {
        let _ = dlerror();
    }
}

#[cfg(unix)]
fn dl_error_message() -> String {
    unsafe {
        let pointer = dlerror();
        if pointer.is_null() {
            String::new()
        } else {
            CStr::from_ptr(pointer).to_string_lossy().to_string()
        }
    }
}

#[cfg(unix)]
const RTLD_NOW: i32 = 2;
#[cfg(target_os = "macos")]
const RTLD_LOCAL: i32 = 4;
#[cfg(all(unix, not(target_os = "macos")))]
const RTLD_LOCAL: i32 = 0;

#[cfg(all(unix, not(target_os = "macos")))]
#[link(name = "dl")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
    fn dlerror() -> *mut c_char;
}

#[cfg(target_os = "macos")]
extern "C" {
    fn dlopen(filename: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
    fn dlerror() -> *mut c_char;
}

#[cfg(windows)]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

/// Loaded native libraries and their extracted staging directory.
pub struct FfiRuntime {
    staging: PathBuf,
    handles: Vec<*mut c_void>,
    symbols: HashMap<String, usize>,
    functions: HashMap<String, FfiFunction>,
    structs: HashMap<String, FfiStruct>,
    library_names: Vec<String>,
}

impl Drop for FfiRuntime {
    fn drop(&mut self) {
        for handle in self.handles.drain(..) {
            unload_library(handle);
        }
        let _ = std::fs::remove_dir_all(&self.staging);
    }
}

impl FfiRuntime {
    pub(crate) fn has_function(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    /// Call a C function described by the embedded manifest.
    pub(crate) fn call(&mut self, name: &str, values: &[Value]) -> Result<Value, String> {
        let function = self.functions.get(name).cloned().ok_or_else(|| {
            format!("VM-fused C interop has no ABI descriptor for function `{name}`")
        })?;
        if matches!(function.ret, FfiType::Unsupported) {
            return Err(format!(
                "VM-fused C interop: function `{name}` returns an unsupported C type (for example a union, bitfield, function pointer with a non-pointer signature, or a struct whose layout could not be resolved); use a native build for this function"
            ));
        }
        for (index, ty) in function.params.iter().enumerate() {
            if matches!(ty, FfiType::Unsupported | FfiType::Void) {
                return Err(format!(
                    "VM-fused C interop: function `{name}` argument {} has an unsupported C parameter type; use a native build for this C library",
                    index + 1
                ));
            }
        }
        if function.params.len() != values.len() {
            return Err(format!(
                "C function `{name}` expects {} argument{}, got {}",
                function.params.len(),
                if function.params.len() == 1 { "" } else { "s" },
                values.len()
            ));
        }
        let address = self.resolve(name)?;
        let structs = &self.structs;
        let mut scratch = Scratch::default();
        let mut arguments: Vec<Vec<u8>> = Vec::with_capacity(function.params.len());
        for (index, (ty, value)) in function.params.iter().zip(values.iter()).enumerate() {
            let context = format!("C function `{name}` argument {}", index + 1);
            let bytes = match ty {
                FfiType::Struct { name: struct_name } => {
                    let definition = structs.get(struct_name).ok_or_else(|| {
                        format!(
                            "{context}: C struct `{struct_name}` is missing from the embedded FFI manifest"
                        )
                    })?;
                    let mut buffer = vec![0u8; definition.size];
                    write_value(ty, value, &mut buffer, 0, structs, &mut scratch, &context)?;
                    buffer
                }
                FfiType::Text => {
                    let Value::Text(text) = value else {
                        return Err(format!(
                            "{context} does not match its C parameter type (expected Text)"
                        ));
                    };
                    let rewritten = self.rewrite_asset_path(text);
                    let mut buffer = vec![0u8; 8];
                    let pointer = scratch
                        .c_string(&rewritten)
                        .map_err(|_| format!("{context} contains a NUL byte"))?;
                    buffer[0..8].copy_from_slice(&(pointer as usize as u64).to_le_bytes());
                    buffer
                }
                _ => {
                    let mut buffer = vec![0u8; 8];
                    write_value(ty, value, &mut buffer, 0, structs, &mut scratch, &context)?;
                    buffer
                }
            };
            arguments.push(bytes);
        }
        let raw = unsafe {
            call_abi(
                address,
                &function.params,
                &function.ret,
                &arguments,
                structs,
                &mut scratch,
            )?
        };
        let context = format!("C function `{name}` return value");
        let value = decode_return(&function.ret, &raw, structs, &context)?;
        drop(scratch);
        Ok(value)
    }

    fn rewrite_asset_path(&self, text: &str) -> String {
        let path = Path::new(text);
        if path.is_absolute() {
            return text.to_string();
        }
        let candidate = self.staging.join(path);
        if candidate.exists() {
            return candidate.to_string_lossy().to_string();
        }
        // VM-fused payloads may be built from a parent directory with
        // `--assets assets/`, or an asset directory root may be stripped by
        // older packs. Try each trailing relative suffix against the private
        // extraction directory before falling back to the working directory.
        let parts: Vec<&str> = text
            .split(['/', '\\'])
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        for start in 1..parts.len() {
            let suffix = parts[start..].join("/");
            let candidate = self.staging.join(&suffix);
            if candidate.exists() {
                return candidate.to_string_lossy().to_string();
            }
        }
        text.to_string()
    }

    fn resolve(&mut self, name: &str) -> Result<usize, String> {
        if let Some(address) = self.symbols.get(name) {
            return Ok(*address);
        }
        let c_name = CString::new(name).map_err(|_| format!("invalid C symbol name `{name}`"))?;
        for handle in &self.handles {
            if let Some(address) = unsafe { resolve_symbol(*handle, &c_name) } {
                self.symbols.insert(name.to_string(), address);
                return Ok(address);
            }
        }
        Err(format!(
            "external C function `{name}` was not found in the bundled native libraries ({})",
            if self.library_names.is_empty() {
                "none".to_string()
            } else {
                self.library_names.join(", ")
            }
        ))
    }
}

#[derive(Default)]
struct Scratch {
    strings: Vec<CString>,
    buffers: Vec<Box<Vec<u8>>>,
    text_lists: Vec<Box<Vec<*const c_char>>>,
    int_lists32: Vec<Box<Vec<i32>>>,
    int_lists64: Vec<Box<Vec<i64>>>,
}

impl Scratch {
    fn bytes(&mut self, data: Vec<u8>) -> *mut u8 {
        let mut boxed = Box::new(data);
        let pointer = boxed.as_mut_ptr();
        self.buffers.push(boxed);
        pointer
    }

    fn c_string(&mut self, text: &str) -> Result<*const c_char, ()> {
        let c_string = CString::new(text).map_err(|_| ())?;
        let pointer = c_string.as_ptr();
        self.strings.push(c_string);
        Ok(pointer)
    }
}

fn ffi_type_size(ty: &FfiType, structs: &HashMap<String, FfiStruct>) -> Result<usize, String> {
    match ty {
        FfiType::Void => Ok(0),
        FfiType::I8 | FfiType::U8 | FfiType::Bool | FfiType::Char => Ok(1),
        FfiType::I16 | FfiType::U16 => Ok(2),
        FfiType::I32 | FfiType::U32 | FfiType::F32 => Ok(4),
        FfiType::I64 | FfiType::U64 | FfiType::F64 => Ok(8),
        FfiType::Text
        | FfiType::TextList
        | FfiType::IntList32
        | FfiType::IntList64
        | FfiType::Pointer
        | FfiType::StructPointer { .. } => Ok(8),
        FfiType::Struct { name } => structs
            .get(name)
            .map(|definition| definition.size)
            .ok_or_else(|| format!("C struct `{name}` is missing from the embedded FFI manifest")),
        FfiType::Array { element, length } => {
            let size = ffi_type_size(element, structs)?;
            size.checked_mul(*length)
                .ok_or_else(|| "C array type is too large".to_string())
        }
        FfiType::Unsupported => Err("unsupported C type".to_string()),
    }
}

fn bounds(dst: &[u8], offset: usize, len: usize, context: &str) -> Result<(), String> {
    if offset.checked_add(len).is_some_and(|end| end <= dst.len()) {
        Ok(())
    } else {
        Err(format!("{context}: internal FFI layout bounds error"))
    }
}

fn write_int_bytes(
    dst: &mut [u8],
    offset: usize,
    value: i64,
    bits: u8,
    context: &str,
) -> Result<(), String> {
    let size = (bits as usize + 7) / 8;
    bounds(dst, offset, size, context)?;
    let bytes = (value as u64).to_le_bytes();
    dst[offset..offset + size].copy_from_slice(&bytes[..size]);
    Ok(())
}

fn read_int_bytes(src: &[u8], offset: usize, bits: u8, signed: bool) -> i64 {
    let size = ((bits as usize + 7) / 8).min(8);
    let mut bytes = [0u8; 8];
    if offset < src.len() {
        let available = (src.len() - offset).min(size);
        bytes[..available].copy_from_slice(&src[offset..offset + available]);
    }
    let raw = u64::from_le_bytes(bytes);
    if signed && size > 0 && size < 8 {
        let shift = 64 - size * 8;
        ((raw << shift) as i64) >> shift
    } else {
        raw as i64
    }
}

fn bytes_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut value = [0u8; 8];
    if offset < bytes.len() {
        let available = (bytes.len() - offset).min(8);
        value[..available].copy_from_slice(&bytes[offset..offset + available]);
    }
    u64::from_le_bytes(value)
}

fn write_value(
    ty: &FfiType,
    value: &Value,
    dst: &mut [u8],
    offset: usize,
    structs: &HashMap<String, FfiStruct>,
    scratch: &mut Scratch,
    context: &str,
) -> Result<(), String> {
    match ty {
        FfiType::Void => Ok(()),
        FfiType::I8
        | FfiType::U8
        | FfiType::I16
        | FfiType::U16
        | FfiType::I32
        | FfiType::U32
        | FfiType::I64
        | FfiType::U64 => {
            let Value::Int(number) = value else {
                return Err(format!("{context} does not match its C integer type"));
            };
            let bits = match ty {
                FfiType::I8 | FfiType::U8 => 8,
                FfiType::I16 | FfiType::U16 => 16,
                FfiType::I32 | FfiType::U32 => 32,
                _ => 64,
            };
            write_int_bytes(dst, offset, *number, bits, context)
        }
        FfiType::F32 => {
            let number = match value {
                Value::Float(number) => *number as f32,
                Value::Int(number) => *number as f32,
                _ => return Err(format!("{context} does not match its C float type")),
            };
            bounds(dst, offset, 4, context)?;
            dst[offset..offset + 4].copy_from_slice(&number.to_bits().to_le_bytes());
            Ok(())
        }
        FfiType::F64 => {
            let number = match value {
                Value::Float(number) => *number,
                Value::Int(number) => *number as f64,
                _ => return Err(format!("{context} does not match its C double type")),
            };
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&number.to_bits().to_le_bytes());
            Ok(())
        }
        FfiType::Bool => {
            let flag = match value {
                Value::Bool(flag) => *flag,
                Value::Int(number) => *number != 0,
                _ => return Err(format!("{context} does not match its C bool type")),
            };
            bounds(dst, offset, 1, context)?;
            dst[offset] = u8::from(flag);
            Ok(())
        }
        FfiType::Char => {
            let code = match value {
                Value::Char(character) => *character as u32,
                Value::Int(number) => *number as u32,
                _ => return Err(format!("{context} does not match its C char type")),
            };
            bounds(dst, offset, 1, context)?;
            dst[offset] = code as u8;
            Ok(())
        }
        FfiType::Text => {
            let text = match value {
                Value::Text(text) => text.as_str(),
                _ => return Err(format!("{context} does not match its C string type")),
            };
            let pointer = scratch
                .c_string(text)
                .map_err(|_| format!("{context} contains a NUL byte"))?;
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&(pointer as usize as u64).to_le_bytes());
            Ok(())
        }
        FfiType::TextList => {
            if let Value::Int(number) = value {
                bounds(dst, offset, 8, context)?;
                dst[offset..offset + 8].copy_from_slice(&(*number as u64).to_le_bytes());
                return Ok(());
            }
            let Value::List(items) = value else {
                return Err(format!("{context} does not match its C string-list type"));
            };
            let mut pointers: Vec<*const c_char> = Vec::with_capacity(items.len() + 1);
            for item in items {
                let Value::Text(text) = item else {
                    return Err(format!(
                        "{context} contains a non-Text item in a C string-list value"
                    ));
                };
                pointers.push(
                    scratch
                        .c_string(text)
                        .map_err(|_| format!("{context} contains text with a NUL byte"))?,
                );
            }
            pointers.push(std::ptr::null());
            let mut boxed = Box::new(pointers);
            let pointer = boxed.as_mut_ptr() as usize as u64;
            scratch.text_lists.push(boxed);
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&pointer.to_le_bytes());
            Ok(())
        }
        FfiType::IntList32 => {
            if let Value::Int(number) = value {
                bounds(dst, offset, 8, context)?;
                dst[offset..offset + 8].copy_from_slice(&(*number as u64).to_le_bytes());
                return Ok(());
            }
            let Value::List(items) = value else {
                return Err(format!("{context} does not match its C int-list type"));
            };
            let mut numbers = Vec::with_capacity(items.len());
            for item in items {
                let Value::Int(number) = item else {
                    return Err(format!(
                        "{context} contains a non-Int item in a C int-list value"
                    ));
                };
                numbers.push(*number as i32);
            }
            let mut boxed = Box::new(numbers);
            let pointer = boxed.as_mut_ptr() as usize as u64;
            scratch.int_lists32.push(boxed);
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&pointer.to_le_bytes());
            Ok(())
        }
        FfiType::IntList64 => {
            if let Value::Int(number) = value {
                bounds(dst, offset, 8, context)?;
                dst[offset..offset + 8].copy_from_slice(&(*number as u64).to_le_bytes());
                return Ok(());
            }
            let Value::List(items) = value else {
                return Err(format!("{context} does not match its C int-list type"));
            };
            let mut numbers = Vec::with_capacity(items.len());
            for item in items {
                let Value::Int(number) = item else {
                    return Err(format!(
                        "{context} contains a non-Int item in a C int-list value"
                    ));
                };
                numbers.push(*number);
            }
            let mut boxed = Box::new(numbers);
            let pointer = boxed.as_mut_ptr() as usize as u64;
            scratch.int_lists64.push(boxed);
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&pointer.to_le_bytes());
            Ok(())
        }
        FfiType::Pointer => {
            let pointer = pointer_value(value, structs, scratch, None, context)?;
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&(pointer as u64).to_le_bytes());
            Ok(())
        }
        FfiType::StructPointer { name } => {
            let pointer = pointer_value(value, structs, scratch, Some(name), context)?;
            bounds(dst, offset, 8, context)?;
            dst[offset..offset + 8].copy_from_slice(&(pointer as u64).to_le_bytes());
            Ok(())
        }
        FfiType::Struct { name } => {
            let definition = structs.get(name).ok_or_else(|| {
                format!("{context}: C struct `{name}` is missing from the embedded FFI manifest")
            })?;
            bounds(dst, offset, definition.size, context)?;
            let fields = match value {
                Value::Record(fields) | Value::Struct { fields, .. } => fields,
                _ => {
                    return Err(format!(
                        "{context} does not match C struct `{name}` (expected a record value)"
                    ));
                }
            };
            for field in &definition.fields {
                let Some((_, field_value)) = fields
                    .iter()
                    .find(|(field_name, _)| field_name == &field.name)
                else {
                    return Err(format!(
                        "{context}: C struct `{name}` is missing field `{}`",
                        field.name
                    ));
                };
                let field_context = format!("{context}, field `{}.{}`", name, field.name);
                write_value(
                    &field.ty,
                    field_value,
                    dst,
                    offset + field.offset,
                    structs,
                    scratch,
                    &field_context,
                )?;
            }
            Ok(())
        }
        FfiType::Array { element, length } => {
            if matches!(**element, FfiType::Char) {
                let text = match value {
                    Value::Text(text) => text.as_str(),
                    Value::List(items) => {
                        let mut bytes = Vec::new();
                        for item in items {
                            let Value::Int(number) = item else {
                                return Err(format!(
                                    "{context} char array contains a non-Int item"
                                ));
                            };
                            bytes.push(*number as u8);
                        }
                        bounds(dst, offset, *length, context)?;
                        let count = bytes.len().min(*length);
                        dst[offset..offset + count].copy_from_slice(&bytes[..count]);
                        return Ok(());
                    }
                    _ => return Err(format!("{context} does not match its fixed char array")),
                };
                let bytes = text.as_bytes();
                if bytes.len() > *length {
                    return Err(format!(
                        "{context} text is too long for a fixed C char array of {length} bytes"
                    ));
                }
                bounds(dst, offset, *length, context)?;
                dst[offset..offset + bytes.len()].copy_from_slice(bytes);
                return Ok(());
            }
            let Value::List(items) = value else {
                return Err(format!("{context} does not match its fixed C array type"));
            };
            let mut cursor = 0usize;
            write_array_flat(
                element,
                *length,
                items,
                &mut cursor,
                dst,
                offset,
                structs,
                scratch,
                context,
            )
        }
        FfiType::Unsupported => Err(format!("{context} has an unsupported C type")),
    }
}

fn pointer_value(
    value: &Value,
    structs: &HashMap<String, FfiStruct>,
    scratch: &mut Scratch,
    struct_name: Option<&str>,
    context: &str,
) -> Result<usize, String> {
    if let Value::Int(number) = value {
        return Ok(*number as usize);
    }
    let Some(name) = struct_name else {
        return Err(format!(
            "{context} does not match its opaque C pointer type (expected Int or a pointer handle)"
        ));
    };
    let definition = structs.get(name).ok_or_else(|| {
        format!("{context}: C struct `{name}` is missing from the embedded FFI manifest")
    })?;
    match value {
        Value::Record(_) | Value::Struct { .. } => {
            let mut buffer = vec![0u8; definition.size];
            write_value(
                &FfiType::Struct { name: name.to_string() },
                value,
                &mut buffer,
                0,
                structs,
                scratch,
                context,
            )?;
            Ok(scratch.bytes(buffer) as usize)
        }
        Value::List(items) => {
            if items.is_empty() {
                return Ok(0);
            }
            let total = definition
                .size
                .checked_mul(items.len())
                .ok_or_else(|| format!("{context}: array is too large"))?;
            let mut buffer = vec![0u8; total];
            for (index, item) in items.iter().enumerate() {
                let item_context = format!("{context}[{index}]");
                write_value(
                    &FfiType::Struct { name: name.to_string() },
                    item,
                    &mut buffer,
                    index * definition.size,
                    structs,
                    scratch,
                    &item_context,
                )?;
            }
            Ok(scratch.bytes(buffer) as usize)
        }
        _ => Err(format!(
            "{context} does not match C struct pointer `{name} *` (expected a struct, list of structs, or pointer handle Int)"
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn write_array_flat(
    element: &FfiType,
    length: usize,
    items: &[Value],
    cursor: &mut usize,
    dst: &mut [u8],
    offset: usize,
    structs: &HashMap<String, FfiStruct>,
    scratch: &mut Scratch,
    context: &str,
) -> Result<(), String> {
    match element {
        FfiType::Array {
            element: inner,
            length: inner_length,
        } => {
            for _ in 0..length {
                write_array_flat(
                    inner,
                    *inner_length,
                    items,
                    cursor,
                    dst,
                    offset,
                    structs,
                    scratch,
                    context,
                )?;
            }
            Ok(())
        }
        _ => {
            let size = ffi_type_size(element, structs)?;
            for index in 0..length {
                if *cursor >= items.len() {
                    break;
                }
                write_value(
                    element,
                    &items[*cursor],
                    dst,
                    offset + index * size,
                    structs,
                    scratch,
                    context,
                )?;
                *cursor += 1;
            }
            if *cursor < items.len() {
                return Err(format!(
                    "{context} has more elements ({}) than the fixed C array length {length}",
                    items.len()
                ));
            }
            Ok(())
        }
    }
}

fn read_value(
    ty: &FfiType,
    src: &[u8],
    offset: usize,
    structs: &HashMap<String, FfiStruct>,
    context: &str,
) -> Result<Value, String> {
    match ty {
        FfiType::Void => Ok(Value::Unit),
        FfiType::I8
        | FfiType::U8
        | FfiType::I16
        | FfiType::U16
        | FfiType::I32
        | FfiType::U32
        | FfiType::I64
        | FfiType::U64 => {
            let (bits, signed) = match ty {
                FfiType::I8 => (8, true),
                FfiType::U8 => (8, false),
                FfiType::I16 => (16, true),
                FfiType::U16 => (16, false),
                FfiType::I32 => (32, true),
                FfiType::U32 => (32, false),
                FfiType::I64 => (64, true),
                _ => (64, false),
            };
            Ok(Value::Int(read_int_bytes(src, offset, bits, signed)))
        }
        FfiType::F32 => {
            let bits = bytes_u64(src, offset) as u32;
            Ok(Value::Float(f32::from_bits(bits) as f64))
        }
        FfiType::F64 => Ok(Value::Float(f64::from_bits(bytes_u64(src, offset)))),
        FfiType::Bool => {
            let byte = src.get(offset).copied().unwrap_or(0);
            Ok(Value::Bool(byte != 0))
        }
        FfiType::Char => {
            let byte = src.get(offset).copied().unwrap_or(0);
            Ok(Value::Char(char::from_u32(byte as u32).unwrap_or('\0')))
        }
        FfiType::Text => {
            let pointer = bytes_u64(src, offset) as usize;
            if pointer == 0 {
                Ok(Value::Text(String::new()))
            } else {
                let text = unsafe { CStr::from_ptr(pointer as *const c_char) }
                    .to_string_lossy()
                    .to_string();
                Ok(Value::Text(text))
            }
        }
        FfiType::TextList => {
            let pointer = bytes_u64(src, offset) as usize;
            if pointer == 0 {
                return Ok(Value::List(Vec::new()));
            }
            let mut items = Vec::new();
            let mut current = pointer as *const *const c_char;
            unsafe {
                let mut count = 0usize;
                while count < 100_000 {
                    let entry = *current;
                    if entry.is_null() {
                        break;
                    }
                    items.push(Value::Text(
                        CStr::from_ptr(entry).to_string_lossy().to_string(),
                    ));
                    current = current.add(1);
                    count += 1;
                }
            }
            Ok(Value::List(items))
        }
        FfiType::IntList32
        | FfiType::IntList64
        | FfiType::Pointer
        | FfiType::StructPointer { .. } => Ok(Value::Int(bytes_u64(src, offset) as i64)),
        FfiType::Struct { name } => {
            let definition = structs.get(name).ok_or_else(|| {
                format!("{context}: C struct `{name}` is missing from the embedded FFI manifest")
            })?;
            let mut fields = Vec::with_capacity(definition.fields.len());
            for field in &definition.fields {
                let field_context = format!("{context}, field `{}.{}`", name, field.name);
                let value = read_value(
                    &field.ty,
                    src,
                    offset + field.offset,
                    structs,
                    &field_context,
                )?;
                fields.push((field.name.clone(), value));
            }
            Ok(Value::Record(fields))
        }
        FfiType::Array { element, length } => {
            if matches!(**element, FfiType::Char) {
                let start = offset.min(src.len());
                let end = (offset + *length).min(src.len());
                let slice = &src[start..end];
                let end = slice
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(slice.len());
                return Ok(Value::Text(
                    String::from_utf8_lossy(&slice[..end]).to_string(),
                ));
            }
            let element_size = ffi_type_size(element, structs)?;
            let mut items = Vec::new();
            read_array_flat(element, *length, src, offset, &mut items, structs, context)?;
            let _ = element_size;
            Ok(Value::List(items))
        }
        FfiType::Unsupported => Err(format!("{context} has an unsupported C type")),
    }
}

fn read_array_flat(
    element: &FfiType,
    length: usize,
    src: &[u8],
    offset: usize,
    items: &mut Vec<Value>,
    structs: &HashMap<String, FfiStruct>,
    context: &str,
) -> Result<(), String> {
    match element {
        FfiType::Array {
            element: inner,
            length: inner_length,
        } => {
            let size = ffi_type_size(element, structs)?;
            for index in 0..length {
                read_array_flat(
                    inner,
                    *inner_length,
                    src,
                    offset + index * size,
                    items,
                    structs,
                    context,
                )?;
            }
            Ok(())
        }
        _ => {
            let size = ffi_type_size(element, structs)?;
            for index in 0..length {
                items.push(read_value(
                    element,
                    src,
                    offset + index * size,
                    structs,
                    context,
                )?);
            }
            Ok(())
        }
    }
}

fn decode_return(
    ty: &FfiType,
    raw: &[u8],
    structs: &HashMap<String, FfiStruct>,
    context: &str,
) -> Result<Value, String> {
    match ty {
        FfiType::Void => Ok(Value::Unit),
        FfiType::Pointer
        | FfiType::StructPointer { .. }
        | FfiType::TextList
        | FfiType::IntList32
        | FfiType::IntList64 => Ok(Value::Int(bytes_u64(raw, 0) as i64)),
        FfiType::Unsupported => Err(format!("{context}: unsupported C return type")),
        _ => read_value(ty, raw, 0, structs, context),
    }
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AbiClass {
    Init,
    Integer,
    Sse,
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
fn merge_class(slot: &mut AbiClass, class: AbiClass) {
    *slot = match (*slot, class) {
        (AbiClass::Init, other) | (other, AbiClass::Init) => other,
        (AbiClass::Integer, _) | (_, AbiClass::Integer) => AbiClass::Integer,
        _ => AbiClass::Sse,
    };
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
fn walk_sysv(
    ty: &FfiType,
    base: usize,
    classes: &mut [AbiClass],
    structs: &HashMap<String, FfiStruct>,
) -> Result<bool, String> {
    match ty {
        FfiType::Void => Ok(true),
        FfiType::Struct { name } => {
            let definition = structs.get(name).ok_or_else(|| {
                format!("C struct `{name}` is missing from the embedded FFI manifest")
            })?;
            for field in &definition.fields {
                if !walk_sysv(&field.ty, base + field.offset, classes, structs)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        FfiType::Array { element, length } => {
            let size = ffi_type_size(element, structs)?;
            for index in 0..*length {
                if !walk_sysv(element, base + index * size, classes, structs)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        FfiType::F32 | FfiType::F64 => {
            let size = if matches!(ty, FfiType::F32) { 4 } else { 8 };
            if size == 0 {
                return Ok(true);
            }
            let start = base / 8;
            let end = (base + size - 1) / 8;
            if start != end || end >= classes.len() {
                return Ok(false);
            }
            merge_class(&mut classes[start], AbiClass::Sse);
            Ok(true)
        }
        FfiType::Unsupported => Err("unsupported C type in struct layout".to_string()),
        _ => {
            let size = ffi_type_size(ty, structs)?;
            if size == 0 {
                return Ok(true);
            }
            let start = base / 8;
            let end = (base + size - 1) / 8;
            if start != end || end >= classes.len() {
                return Ok(false);
            }
            merge_class(&mut classes[start], AbiClass::Integer);
            Ok(true)
        }
    }
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
enum SysVType {
    Void,
    Integer,
    Sse,
    Aggregate(Vec<AbiClass>),
    Memory,
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
fn classify_sysv(ty: &FfiType, structs: &HashMap<String, FfiStruct>) -> Result<SysVType, String> {
    match ty {
        FfiType::Void => Ok(SysVType::Void),
        FfiType::F32 | FfiType::F64 => Ok(SysVType::Sse),
        FfiType::Struct { name } => {
            let definition = structs.get(name).ok_or_else(|| {
                format!("C struct `{name}` is missing from the embedded FFI manifest")
            })?;
            if definition.size == 0 || definition.size > 16 || definition.align > 8 {
                return Ok(SysVType::Memory);
            }
            let mut classes = vec![AbiClass::Init; (definition.size + 7) / 8];
            if !walk_sysv(ty, 0, &mut classes, structs)? {
                return Ok(SysVType::Memory);
            }
            for class in &mut classes {
                if *class == AbiClass::Init {
                    *class = AbiClass::Integer;
                }
            }
            Ok(SysVType::Aggregate(classes))
        }
        FfiType::Array { .. } | FfiType::Unsupported => {
            Err("unsupported C type in function signature".to_string())
        }
        _ => Ok(SysVType::Integer),
    }
}

#[cfg(target_arch = "aarch64")]
fn hfa_info(ty: &FfiType, structs: &HashMap<String, FfiStruct>) -> Option<(u8, usize)> {
    match ty {
        FfiType::F32 => Some((32, 1)),
        FfiType::F64 => Some((64, 1)),
        FfiType::Struct { name } => {
            let definition = structs.get(name)?;
            if definition.fields.is_empty() {
                return None;
            }
            let mut bits: Option<u8> = None;
            let mut count = 0usize;
            for field in &definition.fields {
                let (field_bits, field_count) = hfa_info(&field.ty, structs)?;
                if bits.is_some_and(|existing| existing != field_bits) {
                    return None;
                }
                bits = Some(field_bits);
                count += field_count;
                if count > 4 {
                    return None;
                }
            }
            bits.map(|bits| (bits, count))
        }
        FfiType::Array { element, length } => {
            let (bits, count) = hfa_info(element, structs)?;
            let total = count.checked_mul(*length)?;
            if total <= 4 {
                Some((bits, total))
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(target_arch = "aarch64")]
fn hfa_leaves(
    ty: &FfiType,
    base: usize,
    structs: &HashMap<String, FfiStruct>,
    bits: u8,
    out: &mut Vec<(usize, u8)>,
) -> Result<(), String> {
    match ty {
        FfiType::F32 | FfiType::F64 => {
            out.push((base, bits));
            Ok(())
        }
        FfiType::Struct { name } => {
            let definition = structs.get(name).ok_or_else(|| {
                format!("C struct `{name}` is missing from the embedded FFI manifest")
            })?;
            for field in &definition.fields {
                hfa_leaves(&field.ty, base + field.offset, structs, bits, out)?;
            }
            Ok(())
        }
        FfiType::Array { element, length } => {
            let size = ffi_type_size(element, structs)?;
            for index in 0..*length {
                hfa_leaves(element, base + index * size, structs, bits, out)?;
            }
            Ok(())
        }
        _ => Err("unsupported C type in HFA layout".to_string()),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AbiReturn {
    gpr: [u64; 4],
    flt: [u64; 4],
}

#[cfg(any(
    all(target_arch = "x86_64", not(target_os = "windows")),
    target_arch = "aarch64"
))]
fn stack_place(stack: &mut Vec<u8>, bytes: &[u8], align: usize) {
    let align = align.max(1);
    let offset = (stack.len() + align - 1) / align * align;
    if stack.len() < offset {
        stack.resize(offset, 0);
    }
    stack.extend_from_slice(bytes);
    let padded = (stack.len() + 7) / 8 * 8;
    stack.resize(padded, 0);
}

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
unsafe fn call_abi(
    address: usize,
    params: &[FfiType],
    ret: &FfiType,
    arguments: &[Vec<u8>],
    structs: &HashMap<String, FfiStruct>,
    _scratch: &mut Scratch,
) -> Result<Vec<u8>, String> {
    let ret_kind = classify_sysv(ret, structs)?;
    let ret_size = ffi_type_size(ret, structs).unwrap_or(0);
    let mut gpr = [0u64; 6];
    let mut flt = [0u64; 8];
    let mut stack: Vec<u8> = Vec::new();
    let mut gpr_used = 0usize;
    let mut sret_buffer: Vec<u8> = Vec::new();
    let sret = matches!(&ret_kind, SysVType::Memory);
    if sret {
        sret_buffer.resize(ret_size, 0);
        gpr[0] = sret_buffer.as_mut_ptr() as usize as u64;
        gpr_used = 1;
    }
    let mut flt_next = 0usize;
    for (index, (param, bytes)) in params.iter().zip(arguments.iter()).enumerate() {
        let kind = classify_sysv(param, structs)
            .map_err(|error| format!("argument {}: {error}", index + 1))?;
        match kind {
            SysVType::Void => {
                return Err(format!("argument {} has C void type", index + 1));
            }
            SysVType::Integer => {
                let value = bytes_u64(bytes, 0);
                if gpr_used < gpr.len() {
                    gpr[gpr_used] = value;
                    gpr_used += 1;
                } else {
                    stack_place(&mut stack, &value.to_le_bytes(), 8);
                }
            }
            SysVType::Sse => {
                let value = bytes_u64(bytes, 0);
                if flt_next < flt.len() {
                    flt[flt_next] = value;
                    flt_next += 1;
                } else {
                    stack_place(&mut stack, &value.to_le_bytes(), 8);
                }
            }
            SysVType::Memory => {
                stack_place(&mut stack, bytes, 8);
            }
            SysVType::Aggregate(classes) => {
                let need_gpr = classes
                    .iter()
                    .filter(|class| **class == AbiClass::Integer)
                    .count();
                let need_flt = classes
                    .iter()
                    .filter(|class| **class == AbiClass::Sse)
                    .count();
                if gpr_used + need_gpr <= gpr.len() && flt_next + need_flt <= flt.len() {
                    for (chunk, class) in classes.iter().enumerate() {
                        let value = bytes_u64(bytes, chunk * 8);
                        match class {
                            AbiClass::Integer => {
                                gpr[gpr_used] = value;
                                gpr_used += 1;
                            }
                            AbiClass::Sse => {
                                flt[flt_next] = value;
                                flt_next += 1;
                            }
                            AbiClass::Init => {}
                        }
                    }
                } else {
                    stack_place(&mut stack, bytes, 8);
                }
            }
        }
    }
    let mut result = AbiReturn::default();
    extern "C" {
        fn morrow_ffi_call_sysv(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u8,
            stack_len: usize,
            result: *mut AbiReturn,
        );
    }
    morrow_ffi_call_sysv(
        address,
        gpr.as_ptr(),
        flt.as_ptr(),
        stack.as_ptr(),
        stack.len(),
        &mut result,
    );
    if sret {
        return Ok(sret_buffer);
    }
    match ret_kind {
        SysVType::Void => Ok(Vec::new()),
        SysVType::Integer => Ok(result.gpr[0].to_le_bytes().to_vec()),
        SysVType::Sse => Ok(result.flt[0].to_le_bytes().to_vec()),
        SysVType::Aggregate(classes) => {
            let mut out = vec![0u8; ret_size];
            let mut next_gpr = 0usize;
            let mut next_flt = 0usize;
            for (chunk, class) in classes.iter().enumerate() {
                let value = match class {
                    AbiClass::Integer => {
                        let value = result.gpr[next_gpr];
                        next_gpr += 1;
                        value
                    }
                    AbiClass::Sse => {
                        let value = result.flt[next_flt];
                        next_flt += 1;
                        value
                    }
                    AbiClass::Init => 0,
                };
                let start = chunk * 8;
                if start < out.len() {
                    let available = (out.len() - start).min(8);
                    out[start..start + available]
                        .copy_from_slice(&value.to_le_bytes()[..available]);
                }
            }
            Ok(out)
        }
        SysVType::Memory => Ok(sret_buffer),
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
fn is_windows_small_aggregate(size: usize) -> bool {
    matches!(size, 1 | 2 | 4 | 8)
}

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
unsafe fn call_abi(
    address: usize,
    params: &[FfiType],
    ret: &FfiType,
    arguments: &[Vec<u8>],
    structs: &HashMap<String, FfiStruct>,
    scratch: &mut Scratch,
) -> Result<Vec<u8>, String> {
    let ret_size = ffi_type_size(ret, structs).unwrap_or(0);
    let ret_struct = matches!(ret, FfiType::Struct { .. });
    let ret_sret = ret_struct && !is_windows_small_aggregate(ret_size);
    let mut gpr = [0u64; 4];
    let mut flt = [0u64; 4];
    let mut stack: Vec<u8> = Vec::new();
    let mut sret_buffer: Vec<u8> = Vec::new();
    if ret_sret {
        sret_buffer.resize(ret_size, 0);
        gpr[0] = sret_buffer.as_mut_ptr() as usize as u64;
    }
    let mut slot = if ret_sret { 1usize } else { 0usize };
    let max_slots = 4usize + 1024;
    for (index, (param, bytes)) in params.iter().zip(arguments.iter()).enumerate() {
        if slot >= max_slots {
            return Err("too many C function arguments".to_string());
        }
        match param {
            FfiType::Void | FfiType::Array { .. } | FfiType::Unsupported => {
                return Err(format!(
                    "argument {} has an unsupported C parameter type",
                    index + 1
                ));
            }
            FfiType::F32 | FfiType::F64 => {
                let value = bytes_u64(bytes, 0);
                if slot < 4 {
                    flt[slot] = value;
                } else {
                    put_stack_slot(&mut stack, slot - 4, value);
                }
            }
            FfiType::Struct { .. } => {
                let size = ffi_type_size(param, structs)?;
                if is_windows_small_aggregate(size) {
                    let value = bytes_u64(bytes, 0);
                    if slot < 4 {
                        gpr[slot] = value;
                    } else {
                        put_stack_slot(&mut stack, slot - 4, value);
                    }
                } else {
                    let pointer = scratch.bytes(bytes.clone()) as usize as u64;
                    if slot < 4 {
                        gpr[slot] = pointer;
                    } else {
                        put_stack_slot(&mut stack, slot - 4, pointer);
                    }
                }
            }
            _ => {
                let value = bytes_u64(bytes, 0);
                if slot < 4 {
                    gpr[slot] = value;
                } else {
                    put_stack_slot(&mut stack, slot - 4, value);
                }
            }
        }
        slot += 1;
    }
    let mut result = AbiReturn::default();
    extern "C" {
        fn morrow_ffi_call_win64(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u8,
            stack_len: usize,
            result: *mut AbiReturn,
        );
    }
    morrow_ffi_call_win64(
        address,
        gpr.as_ptr(),
        flt.as_ptr(),
        stack.as_ptr(),
        stack.len(),
        &mut result,
    );
    if ret_sret {
        return Ok(sret_buffer);
    }
    match ret {
        FfiType::Void => Ok(Vec::new()),
        FfiType::F32 | FfiType::F64 => Ok(result.flt[0].to_le_bytes().to_vec()),
        FfiType::Struct { .. } => {
            let full = result.gpr[0].to_le_bytes();
            Ok(full[..ret_size.min(8)].to_vec())
        }
        _ => Ok(result.gpr[0].to_le_bytes().to_vec()),
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
fn put_stack_slot(stack: &mut Vec<u8>, slot: usize, value: u64) {
    let offset = slot * 8;
    if stack.len() < offset + 8 {
        stack.resize(offset + 8, 0);
    }
    stack[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(target_arch = "aarch64")]
unsafe fn call_abi(
    address: usize,
    params: &[FfiType],
    ret: &FfiType,
    arguments: &[Vec<u8>],
    structs: &HashMap<String, FfiStruct>,
    scratch: &mut Scratch,
) -> Result<Vec<u8>, String> {
    let ret_size = ffi_type_size(ret, structs).unwrap_or(0);
    let mut gpr = [0u64; 9];
    let mut flt = [0u64; 8];
    let mut stack: Vec<u8> = Vec::new();
    let mut gpr_used = 0usize;
    let mut flt_used = 0usize;
    let mut ret_hfa: Option<(u8, usize)> = None;
    let mut ret_gpr_chunks = 0usize;
    let mut ret_sret = false;
    let mut sret_buffer: Vec<u8> = Vec::new();
    match ret {
        FfiType::Void => {}
        FfiType::F32 | FfiType::F64 => {}
        FfiType::Struct { .. } => {
            if let Some(info) = hfa_info(ret, structs) {
                ret_hfa = Some(info);
            } else if ret_size > 16 {
                ret_sret = true;
                sret_buffer.resize(ret_size, 0);
                gpr[8] = sret_buffer.as_mut_ptr() as usize as u64;
            } else {
                ret_gpr_chunks = (ret_size + 7) / 8;
            }
        }
        FfiType::Array { .. } | FfiType::Unsupported => {
            return Err("unsupported C return type".to_string());
        }
        _ => {}
    }
    for (index, (param, bytes)) in params.iter().zip(arguments.iter()).enumerate() {
        match param {
            FfiType::Void | FfiType::Array { .. } | FfiType::Unsupported => {
                return Err(format!(
                    "argument {} has an unsupported C parameter type",
                    index + 1
                ));
            }
            FfiType::F32 | FfiType::F64 => {
                let value = bytes_u64(bytes, 0);
                if flt_used < 8 {
                    flt[flt_used] = value;
                    flt_used += 1;
                } else {
                    stack_place(&mut stack, &value.to_le_bytes(), 8);
                }
            }
            FfiType::Struct { .. } => {
                let size = ffi_type_size(param, structs)?;
                if let Some((bits, count)) = hfa_info(param, structs) {
                    if flt_used + count <= 8 {
                        let mut leaves = Vec::new();
                        hfa_leaves(param, 0, structs, bits, &mut leaves)?;
                        for (offset, leaf_bits) in leaves.into_iter().take(count) {
                            let value = if leaf_bits == 32 {
                                bytes_u64(bytes, offset) & 0xffff_ffff
                            } else {
                                bytes_u64(bytes, offset)
                            };
                            flt[flt_used] = value;
                            flt_used += 1;
                        }
                    } else {
                        stack_place(&mut stack, bytes, 8);
                    }
                } else if size > 16 {
                    let pointer = scratch.bytes(bytes.clone()) as usize as u64;
                    if gpr_used < 8 {
                        gpr[gpr_used] = pointer;
                        gpr_used += 1;
                    } else {
                        stack_place(&mut stack, &pointer.to_le_bytes(), 8);
                    }
                } else {
                    let chunks = (size + 7) / 8;
                    if gpr_used + chunks <= 8 {
                        for chunk in 0..chunks {
                            gpr[gpr_used] = bytes_u64(bytes, chunk * 8);
                            gpr_used += 1;
                        }
                    } else {
                        stack_place(&mut stack, bytes, 8);
                    }
                }
            }
            _ => {
                let value = bytes_u64(bytes, 0);
                if gpr_used < 8 {
                    gpr[gpr_used] = value;
                    gpr_used += 1;
                } else {
                    stack_place(&mut stack, &value.to_le_bytes(), 8);
                }
            }
        }
    }
    let mut result = AbiReturn::default();
    extern "C" {
        fn morrow_ffi_call_aarch64(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u8,
            stack_len: usize,
            result: *mut AbiReturn,
        );
    }
    morrow_ffi_call_aarch64(
        address,
        gpr.as_ptr(),
        flt.as_ptr(),
        stack.as_ptr(),
        stack.len(),
        &mut result,
    );
    if ret_sret {
        return Ok(sret_buffer);
    }
    match ret {
        FfiType::Void => Ok(Vec::new()),
        FfiType::F32 | FfiType::F64 => Ok(result.flt[0].to_le_bytes().to_vec()),
        FfiType::Struct { .. } => {
            if let Some((bits, count)) = ret_hfa {
                let mut out = vec![0u8; ret_size];
                let mut leaves = Vec::new();
                hfa_leaves(ret, 0, structs, bits, &mut leaves)?;
                for (index, (offset, leaf_bits)) in leaves.into_iter().take(count).enumerate() {
                    let value = result.flt[index];
                    if leaf_bits == 32 {
                        let start = offset;
                        if start + 4 <= out.len() {
                            out[start..start + 4].copy_from_slice(&(value as u32).to_le_bytes());
                        }
                    } else if offset + 8 <= out.len() {
                        out[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
                    }
                }
                Ok(out)
            } else {
                let mut out = vec![0u8; ret_size];
                for chunk in 0..ret_gpr_chunks {
                    let start = chunk * 8;
                    if start < out.len() {
                        let available = (out.len() - start).min(8);
                        out[start..start + available]
                            .copy_from_slice(&result.gpr[chunk].to_le_bytes()[..available]);
                    }
                }
                Ok(out)
            }
        }
        _ => Ok(result.gpr[0].to_le_bytes().to_vec()),
    }
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
unsafe fn call_abi(
    _address: usize,
    _params: &[FfiType],
    _ret: &FfiType,
    _arguments: &[Vec<u8>],
    _structs: &HashMap<String, FfiStruct>,
    _scratch: &mut Scratch,
) -> Result<Vec<u8>, String> {
    Err("VM-fused C interop is not supported on this CPU architecture".to_string())
}

#[cfg(all(
    target_arch = "x86_64",
    not(any(target_os = "windows", target_os = "macos"))
))]
core::arch::global_asm!(
    r#"
.text
.globl morrow_ffi_call_sysv
.type morrow_ffi_call_sysv,@function
morrow_ffi_call_sysv:
    push rbp
    mov rbp, rsp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov r12, rdi
    mov r13, rsi
    mov r14, rdx
    mov r15, rcx
    mov rbx, r9
    mov rax, r8
    add rax, 15
    and rax, -16
    add rax, 8
    sub rsp, rax
    shr r8, 3
    xor r10, r10
.Lvmf_copy_sysv:
    cmp r10, r8
    jae .Lvmf_args_sysv
    mov r11, [r15 + r10*8]
    mov [rsp + r10*8], r11
    inc r10
    jmp .Lvmf_copy_sysv
.Lvmf_args_sysv:
    mov rdi, [r13 + 0]
    mov rsi, [r13 + 8]
    mov rdx, [r13 + 16]
    mov rcx, [r13 + 24]
    mov r8,  [r13 + 32]
    mov r9,  [r13 + 40]
    movsd xmm0, [r14 + 0]
    movsd xmm1, [r14 + 8]
    movsd xmm2, [r14 + 16]
    movsd xmm3, [r14 + 24]
    movsd xmm4, [r14 + 32]
    movsd xmm5, [r14 + 40]
    movsd xmm6, [r14 + 48]
    movsd xmm7, [r14 + 56]
    call r12
    mov [rbx + 0], rax
    mov [rbx + 8], rdx
    movsd [rbx + 32], xmm0
    movsd [rbx + 40], xmm1
    lea rsp, [rbp - 40]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
"#
);

#[cfg(all(target_arch = "x86_64", target_os = "macos"))]
core::arch::global_asm!(
    r#"
.text
.globl _morrow_ffi_call_sysv
_morrow_ffi_call_sysv:
    push rbp
    mov rbp, rsp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov r12, rdi
    mov r13, rsi
    mov r14, rdx
    mov r15, rcx
    mov rbx, r9
    mov rax, r8
    add rax, 15
    and rax, -16
    add rax, 8
    sub rsp, rax
    shr r8, 3
    xor r10, r10
Lvmf_copy_sysv:
    cmp r10, r8
    jae Lvmf_args_sysv
    mov r11, [r15 + r10*8]
    mov [rsp + r10*8], r11
    inc r10
    jmp Lvmf_copy_sysv
Lvmf_args_sysv:
    mov rdi, [r13 + 0]
    mov rsi, [r13 + 8]
    mov rdx, [r13 + 16]
    mov rcx, [r13 + 24]
    mov r8,  [r13 + 32]
    mov r9,  [r13 + 40]
    movsd xmm0, [r14 + 0]
    movsd xmm1, [r14 + 8]
    movsd xmm2, [r14 + 16]
    movsd xmm3, [r14 + 24]
    movsd xmm4, [r14 + 32]
    movsd xmm5, [r14 + 40]
    movsd xmm6, [r14 + 48]
    movsd xmm7, [r14 + 56]
    call r12
    mov [rbx + 0], rax
    mov [rbx + 8], rdx
    movsd [rbx + 32], xmm0
    movsd [rbx + 40], xmm1
    lea rsp, [rbp - 40]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
"#
);

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
core::arch::global_asm!(
    r#"
.text
.globl morrow_ffi_call_win64
morrow_ffi_call_win64:
    push rbp
    mov rbp, rsp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov r12, rcx
    mov r13, rdx
    mov r14, r8
    mov r15, r9
    mov r10, [rbp + 48]
    mov rbx, [rbp + 56]
    mov rax, r10
    add rax, 15
    and rax, -16
    add rax, 40
    sub rsp, rax
    shr r10, 3
    xor r9, r9
.Lvmf_copy_win:
    cmp r9, r10
    jae .Lvmf_args_win
    mov r11, [r15 + r9*8]
    mov [rsp + 32 + r9*8], r11
    inc r9
    jmp .Lvmf_copy_win
.Lvmf_args_win:
    mov rcx, [r13 + 0]
    mov rdx, [r13 + 8]
    mov r8,  [r13 + 16]
    mov r9,  [r13 + 24]
    movsd xmm0, [r14 + 0]
    movsd xmm1, [r14 + 8]
    movsd xmm2, [r14 + 16]
    movsd xmm3, [r14 + 24]
    call r12
    mov [rbx + 0], rax
    mov [rbx + 8], rdx
    movsd [rbx + 32], xmm0
    movsd [rbx + 40], xmm1
    lea rsp, [rbp - 40]
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
"#
);

#[cfg(all(target_arch = "aarch64", not(target_os = "macos")))]
core::arch::global_asm!(
    r#"
.text
.global morrow_ffi_call_aarch64
morrow_ffi_call_aarch64:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    stp x19, x20, [sp, #-16]!
    stp x21, x22, [sp, #-16]!
    stp x23, x24, [sp, #-16]!
    stp x25, x26, [sp, #-16]!
    mov x19, x0
    mov x20, x1
    mov x21, x2
    mov x22, x3
    mov x23, x4
    mov x24, x5
    add x25, x23, #15
    and x25, x25, #-16
    sub sp, sp, x25
    lsr x9, x23, #3
    mov x10, #0
.Lvmf_copy_arm:
    cmp x10, x9
    b.hs .Lvmf_args_arm
    ldr x11, [x22, x10, lsl #3]
    str x11, [sp, x10, lsl #3]
    add x10, x10, #1
    b .Lvmf_copy_arm
.Lvmf_args_arm:
    ldr x8, [x20, #64]
    ldr x0, [x20, #0]
    ldr x1, [x20, #8]
    ldr x2, [x20, #16]
    ldr x3, [x20, #24]
    ldr x4, [x20, #32]
    ldr x5, [x20, #40]
    ldr x6, [x20, #48]
    ldr x7, [x20, #56]
    ldr d0, [x21, #0]
    ldr d1, [x21, #8]
    ldr d2, [x21, #16]
    ldr d3, [x21, #24]
    ldr d4, [x21, #32]
    ldr d5, [x21, #40]
    ldr d6, [x21, #48]
    ldr d7, [x21, #56]
    blr x19
    str x0, [x24, #0]
    str x1, [x24, #8]
    str d0, [x24, #32]
    str d1, [x24, #40]
    str d2, [x24, #48]
    str d3, [x24, #56]
    add sp, sp, x25
    ldp x25, x26, [sp], #16
    ldp x23, x24, [sp], #16
    ldp x21, x22, [sp], #16
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    ret
"#
);

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
core::arch::global_asm!(
    r#"
.text
.global _morrow_ffi_call_aarch64
_morrow_ffi_call_aarch64:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    stp x19, x20, [sp, #-16]!
    stp x21, x22, [sp, #-16]!
    stp x23, x24, [sp, #-16]!
    stp x25, x26, [sp, #-16]!
    mov x19, x0
    mov x20, x1
    mov x21, x2
    mov x22, x3
    mov x23, x4
    mov x24, x5
    add x25, x23, #15
    and x25, x25, #-16
    sub sp, sp, x25
    lsr x9, x23, #3
    mov x10, #0
Lvmf_copy_arm:
    cmp x10, x9
    b.hs Lvmf_args_arm
    ldr x11, [x22, x10, lsl #3]
    str x11, [sp, x10, lsl #3]
    add x10, x10, #1
    b Lvmf_copy_arm
Lvmf_args_arm:
    ldr x8, [x20, #64]
    ldr x0, [x20, #0]
    ldr x1, [x20, #8]
    ldr x2, [x20, #16]
    ldr x3, [x20, #24]
    ldr x4, [x20, #32]
    ldr x5, [x20, #40]
    ldr x6, [x20, #48]
    ldr x7, [x20, #56]
    ldr d0, [x21, #0]
    ldr d1, [x21, #8]
    ldr d2, [x21, #16]
    ldr d3, [x21, #24]
    ldr d4, [x21, #32]
    ldr d5, [x21, #40]
    ldr d6, [x21, #48]
    ldr d7, [x21, #56]
    blr x19
    str x0, [x24, #0]
    str x1, [x24, #8]
    str d0, [x24, #32]
    str d1, [x24, #40]
    str d2, [x24, #48]
    str d3, [x24, #56]
    add sp, sp, x25
    ldp x25, x26, [sp], #16
    ldp x23, x24, [sp], #16
    ldp x21, x22, [sp], #16
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    ret
"#
);
