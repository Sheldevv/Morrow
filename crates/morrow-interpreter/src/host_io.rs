//! Host standard input and output for `std.io`.
//!
//! Native builds read standard input and flush buffered output before a read,
//! so an interactive prompt is visible before the program waits. The
//! WebAssembly playground passes standard input as a buffer and never touches
//! a host terminal.

use std::io;

#[cfg(not(target_arch = "wasm32"))]
pub fn read_line() -> io::Result<Option<String>> {
    use std::io::BufRead;
    let stdin = io::stdin();
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line)?;
    if read == 0 {
        Ok(None)
    } else {
        Ok(Some(line))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn read_all() -> io::Result<String> {
    use std::io::Read;
    let stdin = io::stdin();
    let mut text = String::new();
    stdin.lock().read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_output(stdout: &str, stderr: &str) {
    use std::io::Write;
    if !stdout.is_empty() {
        let mut out = io::stdout().lock();
        let _ = out.write_all(stdout.as_bytes());
        let _ = out.flush();
    }
    if !stderr.is_empty() {
        let mut err = io::stderr().lock();
        let _ = err.write_all(stderr.as_bytes());
        let _ = err.flush();
    }
}

#[cfg(target_arch = "wasm32")]
pub fn read_line() -> io::Result<Option<String>> {
    Err(io::Error::other(
        "standard input is not available in this build",
    ))
}

#[cfg(target_arch = "wasm32")]
pub fn read_all() -> io::Result<String> {
    Err(io::Error::other(
        "standard input is not available in this build",
    ))
}

#[cfg(target_arch = "wasm32")]
pub fn write_output(_stdout: &str, _stderr: &str) {}
