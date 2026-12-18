//! Standalone MorrowVM runner and fused-application host.
//!
//! Usage: `morrowvm <image.mbc> [program arguments...]`
//!
//! The image is a validated `.mbc` bytecode module. This binary is the
//! distributable form of the VM for custom toolchains and fused executables;
//! it does not compile source code. When a Morrow bytecode payload is appended
//! by `morrow build --fused --target TARGET`, startup detects the footer and
//! runs the embedded application directly.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::ExitCode;

use morrow_bytecode::{embedded_payload, FUSED_FOOTER_LEN, FUSED_MAGIC};

const FUSED_HOST_IDLE: [u8; 16] = *b"MORROW-FUSE-IDLE";
const FUSED_HOST_MARK: [u8; 16] = *b"MORROW-FUSE-HOST";

// `mut` and a volatile read keep the marker a real load: a fused build
// rewrites these bytes in the copy it ships. A runtime whose payload is lost
// can then report that instead of printing the VM usage text.
static mut FUSED_HOST_BINDING: [u8; 16] = FUSED_HOST_IDLE;

// Marker read by `morrow build --fused-vm` before a runtime is used to package
// a VM-fused application. Keep the bytes in the binary.
const FUSED_VM_RUNTIME_MARKER: [u8; 16] = *b"MORROW-VMFUSE-1\0";
static mut FUSED_VM_MARKER_BINDING: [u8; 16] = FUSED_VM_RUNTIME_MARKER;

fn vm_fusion_marker_present() -> bool {
    let pointer = std::ptr::addr_of!(FUSED_VM_MARKER_BINDING) as *const [u8; 16];
    let marker = unsafe { std::ptr::read_volatile(pointer) };
    marker == FUSED_VM_RUNTIME_MARKER
}

fn fused_host_marked() -> bool {
    let pointer = std::ptr::addr_of!(FUSED_HOST_BINDING) as *const [u8; 16];
    let marker = unsafe { std::ptr::read_volatile(pointer) };
    marker == FUSED_HOST_MARK
}

fn footer_has_magic(path: &Path) -> bool {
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

fn fused_payload_from_current_executable() -> Option<Vec<u8>> {
    let path = std::env::current_exe().ok()?;
    let bytes = std::fs::read(&path).ok()?;
    embedded_payload(&bytes).map(|payload| payload.to_vec())
}

fn main() -> ExitCode {
    if !vm_fusion_marker_present() {
        eprintln!("morrowvm: internal error: VM-fusion marker was removed from this runtime");
        return ExitCode::from(1);
    }
    #[cfg(unix)]
    unsafe {
        // Rust ignores SIGPIPE; restore the default so `morrowvm app.mbc | head`
        // exits quietly when the reader closes the pipe.
        unsafe extern "C" {
            fn signal(signal: i32, handler: usize) -> usize;
        }
        const SIGPIPE: i32 = 13;
        const SIG_DFL: usize = 0;
        let _ = signal(SIGPIPE, SIG_DFL);
    }

    if let Some(payload) = fused_payload_from_current_executable() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        return run_image(&payload, args);
    }
    let current_has_footer = std::env::current_exe()
        .ok()
        .is_some_and(|path| footer_has_magic(&path));
    if current_has_footer {
        eprintln!(
            "morrowvm: this fused executable is corrupt: its payload does not match the footer"
        );
        return ExitCode::from(1);
    }
    if fused_host_marked() {
        eprintln!(
            "morrowvm: this executable has no Morrow payload. `strip`, `upx` or a copy that keeps only executable sections removed it. Rebuild with `morrow build --fused --target TARGET`."
        );
        return ExitCode::from(1);
    }

    let mut arguments = std::env::args().skip(1);
    let first = arguments.next();
    let image_path = match first.as_deref() {
        Some("--help") | Some("-h") => {
            println!("usage: morrowvm <image.mbc> [program arguments...]");
            println!("runs a validated Morrow bytecode image with MorrowVM");
            return ExitCode::SUCCESS;
        }
        Some("--version") | Some("-V") => {
            println!("morrowvm {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(path) => path,
        None => {
            eprintln!("usage: morrowvm <image.mbc> [program arguments...]");
            return ExitCode::from(2);
        }
    };
    let bytes = match std::fs::read(image_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("morrowvm: cannot read `{image_path}`: {error}");
            return ExitCode::from(1);
        }
    };
    let program_args: Vec<String> = arguments.collect();
    run_image(&bytes, program_args)
}

fn run_image(bytes: &[u8], program_args: Vec<String>) -> ExitCode {
    match morrow_vm::run_image(bytes, program_args) {
        Ok(result) => {
            print!("{}", result.stdout);
            eprint!("{}", result.stderr);
            ExitCode::from(result.exit_code.clamp(0, 255) as u8)
        }
        Err(error) => {
            eprintln!("morrowvm: {error}");
            ExitCode::from(1)
        }
    }
}
