//! Host system helpers for `std.sys`, `std.time` and `std.cli`.
//!
//! Native builds use the real operating system. The WebAssembly playground is
//! sandboxed: environment variables, processes and clocks are unavailable and
//! return empty values or errors instead of trapping.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessResult {
    pub exit_code: i64,
    pub stdout: String,
    pub stderr: String,
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::ProcessResult;
    use std::io;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    pub fn now_millis() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn monotonic_millis() -> i64 {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        let origin = ORIGIN.get_or_init(Instant::now);
        origin.elapsed().as_millis() as i64
    }

    pub fn sleep_millis(millis: u64) {
        std::thread::sleep(Duration::from_millis(millis));
    }

    pub fn env_get(name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    pub fn env_entries() -> Vec<(String, String)> {
        let mut entries: Vec<(String, String)> = std::env::vars().collect();
        entries.sort();
        entries
    }

    pub fn run_process(program: &str, args: &[String]) -> io::Result<ProcessResult> {
        let output = std::process::Command::new(program).args(args).output()?;
        Ok(ProcessResult {
            exit_code: output.status.code().map(i64::from).unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    pub fn process_id() -> i64 {
        std::process::id() as i64
    }

    pub fn os_name() -> String {
        std::env::consts::OS.to_string()
    }

    pub fn arch() -> String {
        std::env::consts::ARCH.to_string()
    }

    pub fn family() -> String {
        std::env::consts::FAMILY.to_string()
    }

    pub fn path_separator() -> String {
        std::path::MAIN_SEPARATOR.to_string()
    }

    pub fn line_separator() -> String {
        if cfg!(windows) {
            "\r\n".into()
        } else {
            "\n".into()
        }
    }

    pub fn executable_path() -> Option<String> {
        std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }

    pub fn current_dir() -> io::Result<String> {
        std::env::current_dir().map(|path| path.to_string_lossy().into_owned())
    }

    pub fn temp_dir() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    pub fn color_enabled() -> bool {
        use std::io::IsTerminal;
        if std::env::var_os("NO_COLOR").is_some() {
            return false;
        }
        if std::env::var("TERM").is_ok_and(|term| term == "dumb") {
            return false;
        }
        std::io::stdout().is_terminal()
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::ProcessResult;
    use std::io;

    pub fn now_millis() -> i64 {
        0
    }

    pub fn monotonic_millis() -> i64 {
        0
    }

    pub fn sleep_millis(_millis: u64) {}

    pub fn env_get(_name: &str) -> Option<String> {
        None
    }

    pub fn env_entries() -> Vec<(String, String)> {
        Vec::new()
    }

    pub fn run_process(_program: &str, _args: &[String]) -> io::Result<ProcessResult> {
        Err(io::Error::other(
            "spawning processes is not available in this sandbox",
        ))
    }

    pub fn process_id() -> i64 {
        0
    }

    pub fn os_name() -> String {
        "wasm".into()
    }

    pub fn arch() -> String {
        "wasm32".into()
    }

    pub fn family() -> String {
        "wasm".into()
    }

    pub fn path_separator() -> String {
        "/".into()
    }

    pub fn line_separator() -> String {
        "\n".into()
    }

    pub fn executable_path() -> Option<String> {
        None
    }

    pub fn current_dir() -> io::Result<String> {
        Err(io::Error::other(
            "the current directory is not available in this sandbox",
        ))
    }

    pub fn temp_dir() -> String {
        "/tmp".into()
    }

    pub fn color_enabled() -> bool {
        false
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
pub use wasm::*;
