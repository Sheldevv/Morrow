//! Host filesystem for the `Fs` capability.
//!
//! Native builds use the real filesystem. The WebAssembly playground build
//! uses an in-memory filesystem seeded with the example data, so programs can
//! run safely in a browser without touching a real disk.

#[cfg(not(target_arch = "wasm32"))]
pub fn read_text(path: &str) -> std::io::Result<String> {
    std::fs::read_to_string(path)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_text(path: &str, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::io;

    thread_local! {
        static FILES: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
    }

    pub fn read_text(path: &str) -> io::Result<String> {
        let bytes = FILES
            .with(|files| files.borrow().get(path).cloned())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no such file or directory: {path}"),
                )
            })?;
        String::from_utf8(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )
        })
    }

    pub fn write_text(path: &str, text: &str) -> io::Result<()> {
        FILES.with(|files| {
            files
                .borrow_mut()
                .insert(path.to_string(), text.as_bytes().to_vec());
        });
        Ok(())
    }

    pub fn exists(path: &str) -> bool {
        FILES.with(|files| files.borrow().contains_key(path))
    }

    pub fn reset(seed: &[(&str, &str)]) {
        FILES.with(|files| {
            let mut map = files.borrow_mut();
            map.clear();
            for (path, text) in seed {
                map.insert((*path).to_string(), text.as_bytes().to_vec());
            }
        });
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm::{exists, read_text, reset, write_text};
