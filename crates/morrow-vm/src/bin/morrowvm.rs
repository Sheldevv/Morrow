//! Standalone MorrowVM runner.
//!
//! Usage: `morrowvm <image.mbc> [program arguments...]`
//!
//! The image is a validated `.mbc` bytecode module. This binary is the
//! distributable form of the VM for custom toolchains and fused executables;
//! it does not compile source code.

use std::process::ExitCode;

fn main() -> ExitCode {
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
    match morrow_vm::run_image(&bytes, program_args) {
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
