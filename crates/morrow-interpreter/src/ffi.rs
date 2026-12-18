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
pub const FFI_MANIFEST_VERSION: u32 = 1;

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
    Pointer,
    Unsupported,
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
    /// Reserved asset names (under `__morrow_native/lib/`) to extract and load.
    pub libraries: Vec<String>,
    pub functions: Vec<FfiFunction>,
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
#[cfg(not(target_os = "macos"))]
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
        if function.params.len() != values.len() {
            return Err(format!(
                "C function `{name}` expects {} argument{}, got {}",
                function.params.len(),
                if function.params.len() == 1 { "" } else { "s" },
                values.len()
            ));
        }
        if matches!(function.ret, FfiType::Unsupported) {
            return Err(format!(
                "VM-fused C interop: function `{name}` returns a C type that is not supported in the MorrowVM FFI (structs and non-char pointers require a native build)"
            ));
        }
        let address = self.resolve(name)?;
        // Buffers kept alive until after the native call returns.
        let mut strings: Vec<CString> = Vec::new();
        let mut text_lists: Vec<Vec<*const c_char>> = Vec::new();
        let mut int_lists32: Vec<Vec<i32>> = Vec::new();
        let mut int_lists64: Vec<Vec<i64>> = Vec::new();
        let mut arguments: Vec<CallArg> = Vec::new();
        for (index, (ty, value)) in function.params.iter().zip(values.iter()).enumerate() {
            let bad_argument = || {
                format!(
                    "VM-fused C interop: function `{name}` argument {} does not match its C parameter type",
                    index + 1
                )
            };
            match ty {
                FfiType::I8
                | FfiType::U8
                | FfiType::I16
                | FfiType::U16
                | FfiType::I32
                | FfiType::U32
                | FfiType::I64
                | FfiType::U64 => {
                    let Value::Int(number) = value else {
                        return Err(bad_argument());
                    };
                    arguments.push(CallArg::Int(*number as u64));
                }
                FfiType::Bool => {
                    let Value::Bool(flag) = value else {
                        return Err(bad_argument());
                    };
                    arguments.push(CallArg::Int(u64::from(*flag)));
                }
                FfiType::Char => {
                    let code = match value {
                        Value::Char(character) => *character as u32 as u64,
                        Value::Int(number) => *number as u64,
                        _ => return Err(bad_argument()),
                    };
                    arguments.push(CallArg::Int(code));
                }
                FfiType::F32 => {
                    let Value::Float(number) = value else {
                        return Err(bad_argument());
                    };
                    arguments.push(CallArg::Float((*number as f32).to_bits() as u64));
                }
                FfiType::F64 => {
                    let Value::Float(number) = value else {
                        return Err(bad_argument());
                    };
                    arguments.push(CallArg::Float(number.to_bits()));
                }
                FfiType::Text => {
                    let Value::Text(text) = value else {
                        return Err(bad_argument());
                    };
                    let text = self.rewrite_asset_path(text);
                    let c_string = CString::new(text).map_err(|_| {
                        format!(
                            "C function `{name}` argument {} contains a NUL byte",
                            index + 1
                        )
                    })?;
                    let pointer = c_string.as_ptr() as usize as u64;
                    strings.push(c_string);
                    arguments.push(CallArg::Int(pointer));
                }
                FfiType::IntList32 | FfiType::IntList64 => {
                    let Value::List(items) = value else {
                        return Err(bad_argument());
                    };
                    let mut numbers = Vec::with_capacity(items.len());
                    for item in items {
                        let Value::Int(number) = item else {
                            return Err(bad_argument());
                        };
                        numbers.push(*number);
                    }
                    let pointer = if matches!(ty, FfiType::IntList32) {
                        let converted: Vec<i32> =
                            numbers.into_iter().map(|number| number as i32).collect();
                        let pointer = converted.as_ptr() as usize as u64;
                        int_lists32.push(converted);
                        pointer
                    } else {
                        let pointer = numbers.as_ptr() as usize as u64;
                        int_lists64.push(numbers);
                        pointer
                    };
                    arguments.push(CallArg::Int(pointer));
                }
                FfiType::TextList => {
                    let Value::List(items) = value else {
                        return Err(bad_argument());
                    };
                    let mut pointers = Vec::new();
                    for item in items {
                        let Value::Text(text) = item else {
                            return Err(bad_argument());
                        };
                        let c_string = CString::new(text.as_str()).map_err(|_| {
                            format!(
                                "C function `{name}` argument {} contains a NUL byte",
                                index + 1
                            )
                        })?;
                        pointers.push(c_string.as_ptr());
                        strings.push(c_string);
                    }
                    pointers.push(std::ptr::null());
                    let pointer = pointers.as_ptr() as usize as u64;
                    text_lists.push(pointers);
                    arguments.push(CallArg::Int(pointer));
                }
                FfiType::Pointer => {
                    let Value::Int(number) = value else {
                        return Err(bad_argument());
                    };
                    arguments.push(CallArg::Int(*number as u64));
                }
                FfiType::Void | FfiType::Unsupported => {
                    return Err(format!(
                        "VM-fused C interop: function `{name}` has an unsupported C parameter type at argument {}; use a native build for this C library",
                        index + 1
                    ));
                }
            }
        }
        let result = unsafe { call_raw(address, &arguments)? };
        drop(strings);
        drop(text_lists);
        drop(int_lists32);
        drop(int_lists64);
        match function.ret {
            FfiType::Void => Ok(Value::Unit),
            FfiType::I8 => Ok(Value::Int(i64::from(result.int0 as u8 as i8))),
            FfiType::U8 => Ok(Value::Int(i64::from(result.int0 as u8))),
            FfiType::I16 => Ok(Value::Int(i64::from(result.int0 as u16 as i16))),
            FfiType::U16 => Ok(Value::Int(i64::from(result.int0 as u16))),
            FfiType::I32 => Ok(Value::Int(i64::from(result.int0 as u32 as i32))),
            FfiType::U32 => Ok(Value::Int(i64::from(result.int0 as u32))),
            FfiType::I64 | FfiType::U64 => Ok(Value::Int(result.int0 as i64)),
            FfiType::Bool => Ok(Value::Bool(result.int0 != 0)),
            FfiType::Char => Ok(Value::Char(
                char::from_u32(result.int0 as u8 as u32).unwrap_or('\0'),
            )),
            FfiType::F32 => Ok(Value::Float(f32::from_bits(result.flt0 as u32) as f64)),
            FfiType::F64 => Ok(Value::Float(f64::from_bits(result.flt0))),
            FfiType::Text => {
                if result.int0 == 0 {
                    Ok(Value::Text(String::new()))
                } else {
                    let text = unsafe { CStr::from_ptr(result.int0 as usize as *const c_char) }
                        .to_string_lossy()
                        .to_string();
                    Ok(Value::Text(text))
                }
            }
            FfiType::TextList
            | FfiType::IntList32
            | FfiType::IntList64
            | FfiType::Pointer
            | FfiType::Unsupported => Err(format!(
                "VM-fused C interop: function `{name}` returns a pointer type that is not supported in the MorrowVM FFI; use a native build for this function"
            )),
        }
    }

    fn rewrite_asset_path(&self, text: &str) -> String {
        let path = Path::new(text);
        if path.is_absolute() {
            return text.to_string();
        }
        let candidate = self.staging.join(path);
        if candidate.exists() {
            candidate.to_string_lossy().to_string()
        } else {
            text.to_string()
        }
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

enum CallArg {
    Int(u64),
    Float(u64),
}

struct RawResult {
    int0: u64,
    flt0: u64,
}

#[repr(C)]
struct AbiReturn {
    int0: u64,
    int1: u64,
    flt0: u64,
    flt1: u64,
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
    shl rax, 3
    add rax, 15
    and rax, -16
    add rax, 8
    sub rsp, rax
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
    movsd [rbx + 16], xmm0
    movsd [rbx + 24], xmm1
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
    shl rax, 3
    add rax, 15
    and rax, -16
    add rax, 8
    sub rsp, rax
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
    movsd [rbx + 16], xmm0
    movsd [rbx + 24], xmm1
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
    mov r12, rdi
    mov r13, rsi
    mov r14, rdx
    mov r15, rcx
    mov rbx, r9
    mov rax, r8
    shl rax, 3
    add rax, 15
    and rax, -16
    add rax, 40
    sub rsp, rax
    xor r10, r10
.Lvmf_copy_win:
    cmp r10, r8
    jae .Lvmf_args_win
    mov r11, [r15 + r10*8]
    mov [rsp + 32 + r10*8], r11
    inc r10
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
    movsd [rbx + 16], xmm0
    movsd [rbx + 24], xmm1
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
    lsl x25, x23, #3
    add x25, x25, #15
    and x25, x25, #-16
    sub sp, sp, x25
    mov x10, #0
.Lvmf_copy_arm:
    cmp x10, x23
    b.hs .Lvmf_args_arm
    ldr x11, [x22, x10, lsl #3]
    str x11, [sp, x10, lsl #3]
    add x10, x10, #1
    b .Lvmf_copy_arm
.Lvmf_args_arm:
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
    str d0, [x24, #16]
    str d1, [x24, #24]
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
    lsl x25, x23, #3
    add x25, x25, #15
    and x25, x25, #-16
    sub sp, sp, x25
    mov x10, #0
Lvmf_copy_arm:
    cmp x10, x23
    b.hs Lvmf_args_arm
    ldr x11, [x22, x10, lsl #3]
    str x11, [sp, x10, lsl #3]
    add x10, x10, #1
    b Lvmf_copy_arm
Lvmf_args_arm:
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
    str d0, [x24, #16]
    str d1, [x24, #24]
    add sp, sp, x25
    ldp x25, x26, [sp], #16
    ldp x23, x24, [sp], #16
    ldp x21, x22, [sp], #16
    ldp x19, x20, [sp], #16
    ldp x29, x30, [sp], #16
    ret
"#
);

#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
unsafe fn call_raw(address: usize, args: &[CallArg]) -> Result<RawResult, String> {
    let mut gpr = [0u64; 6];
    let mut flt = [0u64; 8];
    let mut stack = Vec::new();
    let mut gpr_used = 0usize;
    let mut flt_used = 0usize;
    for arg in args {
        match arg {
            CallArg::Int(value) => {
                if gpr_used < 6 {
                    gpr[gpr_used] = *value;
                    gpr_used += 1;
                } else {
                    stack.push(*value);
                }
            }
            CallArg::Float(value) => {
                if flt_used < 8 {
                    flt[flt_used] = *value;
                    flt_used += 1;
                } else {
                    stack.push(*value);
                }
            }
        }
    }
    let mut result = AbiReturn {
        int0: 0,
        int1: 0,
        flt0: 0,
        flt1: 0,
    };
    extern "C" {
        fn morrow_ffi_call_sysv(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u64,
            stack_count: usize,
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
    Ok(RawResult {
        int0: result.int0,
        flt0: result.flt0,
    })
}

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
unsafe fn call_raw(address: usize, args: &[CallArg]) -> Result<RawResult, String> {
    let mut gpr = [0u64; 4];
    let mut flt = [0u64; 4];
    let mut stack = Vec::new();
    let mut gpr_used = 0usize;
    let mut flt_used = 0usize;
    for arg in args {
        match arg {
            CallArg::Int(value) => {
                if gpr_used < 4 {
                    gpr[gpr_used] = *value;
                    gpr_used += 1;
                } else {
                    stack.push(*value);
                }
            }
            CallArg::Float(value) => {
                if flt_used < 4 {
                    flt[flt_used] = *value;
                    flt_used += 1;
                } else {
                    stack.push(*value);
                }
            }
        }
    }
    let mut result = AbiReturn {
        int0: 0,
        int1: 0,
        flt0: 0,
        flt1: 0,
    };
    extern "C" {
        fn morrow_ffi_call_win64(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u64,
            stack_count: usize,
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
    Ok(RawResult {
        int0: result.int0,
        flt0: result.flt0,
    })
}

#[cfg(target_arch = "aarch64")]
unsafe fn call_raw(address: usize, args: &[CallArg]) -> Result<RawResult, String> {
    let mut gpr = [0u64; 8];
    let mut flt = [0u64; 8];
    let mut stack = Vec::new();
    let mut gpr_used = 0usize;
    let mut flt_used = 0usize;
    for arg in args {
        match arg {
            CallArg::Int(value) => {
                if gpr_used < 8 {
                    gpr[gpr_used] = *value;
                    gpr_used += 1;
                } else {
                    stack.push(*value);
                }
            }
            CallArg::Float(value) => {
                if flt_used < 8 {
                    flt[flt_used] = *value;
                    flt_used += 1;
                } else {
                    stack.push(*value);
                }
            }
        }
    }
    let mut result = AbiReturn {
        int0: 0,
        int1: 0,
        flt0: 0,
        flt1: 0,
    };
    extern "C" {
        fn morrow_ffi_call_aarch64(
            address: usize,
            gpr: *const u64,
            flt: *const u64,
            stack: *const u64,
            stack_count: usize,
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
    Ok(RawResult {
        int0: result.int0,
        flt0: result.flt0,
    })
}

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
unsafe fn call_raw(_address: usize, _args: &[CallArg]) -> Result<RawResult, String> {
    Err("VM-fused C interop is not supported on this CPU architecture".to_string())
}
