//! Host filesystem for the `Fs` capability and `std.fs` path helpers.
//!
//! Native builds use the real filesystem. The WebAssembly playground build
//! uses an in-memory filesystem seeded with the example data, so programs can
//! run safely in a browser without touching a real disk.

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fs::{self, OpenOptions};
    use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
    use std::path::{Component, Path, PathBuf};
    use std::time::UNIX_EPOCH;

    /// An open buffered file handle owned by the interpreter.
    pub enum OpenFile {
        Read(BufReader<fs::File>),
        Write(BufWriter<fs::File>),
    }

    impl OpenFile {
        pub fn open_read(path: &str) -> io::Result<OpenFile> {
            let file = fs::File::open(path)?;
            Ok(OpenFile::Read(BufReader::new(file)))
        }

        pub fn open_write(path: &str, append: bool) -> io::Result<OpenFile> {
            let file = if append {
                OpenOptions::new().create(true).append(true).open(path)?
            } else {
                OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(path)?
            };
            Ok(OpenFile::Write(BufWriter::new(file)))
        }

        pub fn read_line(&mut self) -> io::Result<Option<String>> {
            let OpenFile::Read(reader) = self else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for reading",
                ));
            };
            let mut line = String::new();
            let read = reader.read_line(&mut line)?;
            if read == 0 {
                Ok(None)
            } else {
                Ok(Some(line))
            }
        }

        pub fn read_all(&mut self) -> io::Result<String> {
            let OpenFile::Read(reader) = self else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for reading",
                ));
            };
            let mut text = String::new();
            reader.read_to_string(&mut text)?;
            Ok(text)
        }

        pub fn read_bytes(&mut self, max: usize) -> io::Result<Vec<u8>> {
            let OpenFile::Read(reader) = self else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for reading",
                ));
            };
            let mut bytes = Vec::new();
            reader.take(max as u64).read_to_end(&mut bytes)?;
            Ok(bytes)
        }

        pub fn write(&mut self, text: &str) -> io::Result<()> {
            self.write_bytes(text.as_bytes())
        }

        pub fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
            let OpenFile::Write(writer) = self else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for writing",
                ));
            };
            writer.write_all(bytes)
        }

        pub fn flush(&mut self) -> io::Result<()> {
            let OpenFile::Write(writer) = self else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for writing",
                ));
            };
            writer.flush()
        }

        pub fn close(&mut self) -> io::Result<()> {
            match self {
                OpenFile::Read(_) => Ok(()),
                OpenFile::Write(writer) => writer.flush(),
            }
        }
    }

    pub fn read_text(path: &str) -> io::Result<String> {
        fs::read_to_string(path)
    }

    pub fn write_text(path: &str, text: &str) -> io::Result<()> {
        fs::write(path, text)
    }

    pub fn append_text(path: &str, text: &str) -> io::Result<()> {
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(text.as_bytes())
    }

    pub fn read_bytes(path: &str) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    pub fn write_bytes(path: &str, bytes: &[u8]) -> io::Result<()> {
        fs::write(path, bytes)
    }

    pub fn exists(path: &str) -> bool {
        Path::new(path).exists()
    }

    pub fn is_file(path: &str) -> bool {
        Path::new(path).is_file()
    }

    pub fn is_dir(path: &str) -> bool {
        Path::new(path).is_dir()
    }

    pub fn copy_path(from: &str, to: &str) -> io::Result<()> {
        fs::copy(from, to).map(|_| ())
    }

    pub fn rename_path(from: &str, to: &str) -> io::Result<()> {
        fs::rename(from, to)
    }

    pub fn remove_file(path: &str) -> io::Result<()> {
        fs::remove_file(path)
    }

    pub fn remove_dir(path: &str) -> io::Result<()> {
        fs::remove_dir(path)
    }

    pub fn remove_dir_all(path: &str) -> io::Result<()> {
        fs::remove_dir_all(path)
    }

    pub fn create_dir(path: &str) -> io::Result<()> {
        fs::create_dir(path)
    }

    pub fn create_dir_all(path: &str) -> io::Result<()> {
        fs::create_dir_all(path)
    }

    pub fn list_dir(path: &str) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }

    fn walk_into(base: &Path, current: &Path, out: &mut Vec<String>) -> io::Result<()> {
        let mut entries = fs::read_dir(current)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort();
        for entry in entries {
            let relative = entry
                .strip_prefix(base)
                .unwrap_or(&entry)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(relative);
            if entry.is_dir() {
                walk_into(base, &entry, out)?;
            }
        }
        Ok(())
    }

    /// Every entry below `path` (files and directories), relative to `path`,
    /// with forward slashes and in sorted order. `path` itself is excluded.
    pub fn walk_dir(path: &str) -> io::Result<Vec<String>> {
        let base = Path::new(path);
        if !base.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such directory: {path}"),
            ));
        }
        let mut out = Vec::new();
        walk_into(base, base, &mut out)?;
        Ok(out)
    }

    pub fn file_size(path: &str) -> io::Result<u64> {
        Ok(fs::metadata(path)?.len())
    }

    pub fn modified_millis(path: &str) -> io::Result<u64> {
        let modified = fs::metadata(path)?.modified()?;
        Ok(modified
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0))
    }

    pub fn is_read_only(path: &str) -> bool {
        fs::metadata(path)
            .map(|metadata| metadata.permissions().readonly())
            .unwrap_or(false)
    }

    pub fn set_read_only(path: &str, read_only: bool) -> io::Result<()> {
        let metadata = fs::metadata(path)?;
        let mut permissions = metadata.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = permissions.mode();
            if read_only {
                permissions.set_mode(mode & !0o222);
            } else if mode & 0o200 == 0 {
                // Restore owner write access; leave execute and group bits.
                permissions.set_mode(mode | 0o200);
            }
        }
        #[cfg(not(unix))]
        {
            permissions.set_readonly(read_only);
        }
        fs::set_permissions(path, permissions)
    }

    pub fn join_path(a: &str, b: &str) -> String {
        if b.is_empty() {
            return a.to_string();
        }
        Path::new(a).join(b).to_string_lossy().into_owned()
    }

    pub fn parent_path(path: &str) -> Option<String> {
        let parent = Path::new(path).parent()?;
        let text = parent.to_string_lossy().into_owned();
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    pub fn file_name(path: &str) -> Option<String> {
        Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    pub fn file_stem(path: &str) -> Option<String> {
        Path::new(path)
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
    }

    pub fn extension(path: &str) -> Option<String> {
        Path::new(path)
            .extension()
            .map(|name| name.to_string_lossy().into_owned())
    }

    pub fn is_absolute_path(path: &str) -> bool {
        Path::new(path).is_absolute()
    }

    pub fn normalize_path(path: &str) -> String {
        let source = Path::new(path);
        let mut rooted = false;
        let mut prefix: Option<std::ffi::OsString> = None;
        let mut parts: Vec<std::ffi::OsString> = Vec::new();
        for component in source.components() {
            match component {
                Component::Prefix(value) => prefix = Some(value.as_os_str().to_os_string()),
                Component::RootDir => rooted = true,
                Component::CurDir => {}
                Component::ParentDir => {
                    let can_pop = parts
                        .last()
                        .is_some_and(|last| last != std::ffi::OsStr::new(".."));
                    if can_pop {
                        parts.pop();
                    } else if !rooted {
                        parts.push("..".into());
                    }
                }
                Component::Normal(value) => parts.push(value.to_os_string()),
            }
        }
        let mut out = PathBuf::new();
        if let Some(prefix) = prefix {
            out.push(prefix);
        }
        if rooted {
            out.push(std::path::MAIN_SEPARATOR.to_string());
        }
        for part in &parts {
            out.push(part);
        }
        if out.as_os_str().is_empty() {
            ".".into()
        } else {
            out.to_string_lossy().into_owned()
        }
    }

    pub fn resolve_path(base: &str, path: &str) -> String {
        if is_absolute_path(path) {
            normalize_path(path)
        } else {
            normalize_path(&join_path(base, path))
        }
    }

    pub fn path_components(path: &str) -> Vec<String> {
        let mut out = Vec::new();
        for component in Path::new(path).components() {
            match component {
                Component::Prefix(value) => {
                    out.push(value.as_os_str().to_string_lossy().into_owned())
                }
                Component::RootDir => out.push(std::path::MAIN_SEPARATOR.to_string()),
                Component::CurDir => {}
                Component::ParentDir => out.push("..".into()),
                Component::Normal(value) => out.push(value.to_string_lossy().into_owned()),
            }
        }
        out
    }

    pub fn separator() -> &'static str {
        std::path::MAIN_SEPARATOR_STR
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::io;

    thread_local! {
        static FILES: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
        static DIRS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    }

    fn normalize(path: &str) -> String {
        normalize_path(path)
    }

    pub fn join_path(a: &str, b: &str) -> String {
        if b.is_empty() {
            return a.to_string();
        }
        if is_absolute_path(b) {
            return normalize(b);
        }
        if a.is_empty() || a == "/" {
            format!("/{}", b.trim_start_matches('/'))
        } else {
            format!("{}/{}", a.trim_end_matches('/'), b)
        }
    }

    pub fn parent_path(path: &str) -> Option<String> {
        let normalized = normalize(path);
        if normalized == "/" || normalized == "." {
            return None;
        }
        let index = normalized.rfind('/')?;
        if index == 0 {
            Some("/".into())
        } else {
            Some(normalized[..index].to_string())
        }
    }

    pub fn file_name(path: &str) -> Option<String> {
        let normalized = normalize(path);
        if normalized == "/" || normalized == "." {
            return None;
        }
        normalized.rsplit('/').next().map(str::to_string)
    }

    pub fn file_stem(path: &str) -> Option<String> {
        let name = file_name(path)?;
        if let Some(index) = name.rfind('.') {
            if index > 0 {
                return Some(name[..index].to_string());
            }
        }
        Some(name)
    }

    pub fn extension(path: &str) -> Option<String> {
        let name = file_name(path)?;
        let index = name.rfind('.')?;
        if index == 0 || index + 1 >= name.len() {
            None
        } else {
            Some(name[index + 1..].to_string())
        }
    }

    pub fn is_absolute_path(path: &str) -> bool {
        path.starts_with('/')
    }

    pub fn normalize_path(path: &str) -> String {
        let replaced = path.replace('\\', "/");
        let rooted = replaced.starts_with('/');
        let mut parts: Vec<&str> = Vec::new();
        for part in replaced.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|last| *last != "..") {
                        parts.pop();
                    } else if !rooted {
                        parts.push("..");
                    }
                }
                other => parts.push(other),
            }
        }
        if rooted {
            format!("/{}", parts.join("/"))
        } else if parts.is_empty() {
            ".".into()
        } else {
            parts.join("/")
        }
    }

    pub fn resolve_path(base: &str, path: &str) -> String {
        if is_absolute_path(path) {
            normalize_path(path)
        } else {
            normalize_path(&join_path(base, path))
        }
    }

    pub fn path_components(path: &str) -> Vec<String> {
        // Match the native component split: drop `.` and empty components but
        // keep `..` as written so callers can inspect relative structure.
        let text = path.replace('\\', "/");
        let mut out = Vec::new();
        if text.starts_with('/') {
            out.push("/".into());
        }
        for part in text.split('/') {
            if !part.is_empty() && part != "." {
                out.push(part.to_string());
            }
        }
        out
    }

    pub fn separator() -> &'static str {
        "/"
    }

    fn is_dir_key(key: &str) -> bool {
        let prefix = format!("{}/", key.trim_end_matches('/'));
        DIRS.with(|dirs| dirs.borrow().contains(key.trim_end_matches('/')))
            || FILES.with(|files| files.borrow().keys().any(|path| path.starts_with(&prefix)))
    }

    fn require_dir(path: &str) -> io::Result<()> {
        let key = normalize(path);
        if key == "." || key == "/" || is_dir_key(&key) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such directory: {path}"),
            ))
        }
    }

    fn prefix_for(path: &str) -> String {
        let key = normalize(path);
        if key == "/" || key == "." {
            String::new()
        } else {
            format!("{key}/")
        }
    }

    pub struct OpenFile {
        kind: OpenKind,
    }

    enum OpenKind {
        Read {
            path: String,
            position: usize,
        },
        Write {
            path: String,
            buffer: Vec<u8>,
            append: bool,
        },
    }

    impl OpenFile {
        pub fn open_read(path: &str) -> io::Result<OpenFile> {
            let key = normalize(path);
            let exists = FILES.with(|files| files.borrow().contains_key(&key));
            if !exists {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no such file or directory: {path}"),
                ));
            }
            Ok(OpenFile {
                kind: OpenKind::Read {
                    path: key,
                    position: 0,
                },
            })
        }

        pub fn open_write(path: &str, append: bool) -> io::Result<OpenFile> {
            let key = normalize(path);
            if let Some(parent) = parent_path(&key) {
                if parent != "/" && parent != "." {
                    require_dir(&parent)?;
                }
            }
            if !append {
                FILES.with(|files| {
                    files.borrow_mut().insert(key.clone(), Vec::new());
                });
            }
            Ok(OpenFile {
                kind: OpenKind::Write {
                    path: key,
                    buffer: Vec::new(),
                    append,
                },
            })
        }

        fn read_source(&self) -> io::Result<String> {
            let OpenKind::Read { path, .. } = &self.kind else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for reading",
                ));
            };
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

        pub fn read_line(&mut self) -> io::Result<Option<String>> {
            let text = self.read_source()?;
            let OpenKind::Read { position, .. } = &mut self.kind else {
                unreachable!()
            };
            if *position >= text.len() {
                return Ok(None);
            }
            let rest = &text[*position..];
            let end = match rest.find('\n') {
                Some(index) => index + 1,
                None => rest.len(),
            };
            *position += end;
            Ok(Some(rest[..end].to_string()))
        }

        pub fn read_all(&mut self) -> io::Result<String> {
            let text = self.read_source()?;
            let OpenKind::Read { position, .. } = &mut self.kind else {
                unreachable!()
            };
            let rest = if *position >= text.len() {
                String::new()
            } else {
                text[*position..].to_string()
            };
            *position = text.len();
            Ok(rest)
        }

        pub fn read_bytes(&mut self, max: usize) -> io::Result<Vec<u8>> {
            let text = self.read_source()?;
            let OpenKind::Read { position, .. } = &mut self.kind else {
                unreachable!()
            };
            let bytes = text.as_bytes();
            let start = (*position).min(bytes.len());
            let end = (start + max).min(bytes.len());
            *position = end;
            Ok(bytes[start..end].to_vec())
        }

        pub fn write(&mut self, text: &str) -> io::Result<()> {
            self.write_bytes(text.as_bytes())
        }

        pub fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
            let OpenKind::Write { buffer, .. } = &mut self.kind else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for writing",
                ));
            };
            buffer.extend_from_slice(bytes);
            Ok(())
        }

        pub fn flush(&mut self) -> io::Result<()> {
            let OpenKind::Write {
                path,
                buffer,
                append,
            } = &mut self.kind
            else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file was not opened for writing",
                ));
            };
            if buffer.is_empty() {
                if *append {
                    // Make sure the file exists even when nothing was appended.
                    FILES.with(|files| {
                        files.borrow_mut().entry(path.clone()).or_default();
                    });
                }
                // A flush or close with no pending bytes must not erase data
                // that an earlier flush already stored.
                return Ok(());
            }
            FILES.with(|files| {
                let mut map = files.borrow_mut();
                if *append {
                    map.entry(path.clone())
                        .or_default()
                        .extend(buffer.drain(..));
                } else {
                    map.insert(path.clone(), std::mem::take(buffer));
                }
            });
            Ok(())
        }

        pub fn close(&mut self) -> io::Result<()> {
            match &mut self.kind {
                OpenKind::Read { .. } => Ok(()),
                OpenKind::Write { .. } => self.flush(),
            }
        }
    }

    pub fn read_text(path: &str) -> io::Result<String> {
        let key = normalize(path);
        let bytes = FILES
            .with(|files| files.borrow().get(&key).cloned())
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

    fn write_key(path: &str, bytes: Vec<u8>) -> io::Result<()> {
        let key = normalize(path);
        if let Some(parent) = parent_path(&key) {
            if parent != "/" && parent != "." {
                require_dir(&parent)?;
            }
        }
        if is_dir_key(&key) {
            return Err(io::Error::other(format!("path is a directory: {path}")));
        }
        FILES.with(|files| {
            files.borrow_mut().insert(key, bytes);
        });
        Ok(())
    }

    pub fn write_text(path: &str, text: &str) -> io::Result<()> {
        write_key(path, text.as_bytes().to_vec())
    }

    pub fn append_text(path: &str, text: &str) -> io::Result<()> {
        let key = normalize(path);
        FILES.with(|files| {
            files
                .borrow_mut()
                .entry(key)
                .or_default()
                .extend_from_slice(text.as_bytes());
        });
        Ok(())
    }

    pub fn read_bytes(path: &str) -> io::Result<Vec<u8>> {
        let key = normalize(path);
        FILES
            .with(|files| files.borrow().get(&key).cloned())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no such file or directory: {path}"),
                )
            })
    }

    pub fn write_bytes(path: &str, bytes: &[u8]) -> io::Result<()> {
        write_key(path, bytes.to_vec())
    }

    pub fn exists(path: &str) -> bool {
        let key = normalize(path);
        if key == "/" || key == "." {
            return true;
        }
        FILES.with(|files| files.borrow().contains_key(&key)) || is_dir_key(&key)
    }

    pub fn is_file(path: &str) -> bool {
        let key = normalize(path);
        FILES.with(|files| files.borrow().contains_key(&key))
    }

    pub fn is_dir(path: &str) -> bool {
        let key = normalize(path);
        key == "/" || key == "." || is_dir_key(&key)
    }

    pub fn copy_path(from: &str, to: &str) -> io::Result<()> {
        let bytes = read_bytes(from)?;
        write_bytes(to, &bytes)
    }

    pub fn rename_path(from: &str, to: &str) -> io::Result<()> {
        let from_key = normalize(from);
        let to_key = normalize(to);
        let bytes = FILES
            .with(|files| files.borrow_mut().remove(&from_key))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no such file or directory: {from}"),
                )
            })?;
        write_key(&to_key, bytes)
    }

    pub fn remove_file(path: &str) -> io::Result<()> {
        let key = normalize(path);
        let removed = FILES.with(|files| files.borrow_mut().remove(&key));
        if removed.is_some() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such file: {path}"),
            ))
        }
    }

    pub fn remove_dir(path: &str) -> io::Result<()> {
        let key = normalize(path);
        let prefix = prefix_for(&key);
        let has_children = FILES.with(|files| {
            files
                .borrow()
                .keys()
                .any(|candidate| candidate.starts_with(&prefix))
        }) || DIRS.with(|dirs| {
            dirs.borrow()
                .iter()
                .any(|candidate| candidate.starts_with(&prefix))
        });
        if has_children {
            return Err(io::Error::other(format!("directory is not empty: {path}")));
        }
        let removed = DIRS.with(|dirs| dirs.borrow_mut().remove(&key));
        if removed || is_dir_key(&key) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such directory: {path}"),
            ))
        }
    }

    pub fn remove_dir_all(path: &str) -> io::Result<()> {
        let key = normalize(path);
        let prefix = prefix_for(&key);
        if !is_dir_key(&key) && key != "/" && key != "." {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such directory: {path}"),
            ));
        }
        FILES.with(|files| {
            files
                .borrow_mut()
                .retain(|candidate, _| !candidate.starts_with(&prefix));
        });
        DIRS.with(|dirs| {
            let mut dirs = dirs.borrow_mut();
            dirs.remove(&key);
            dirs.retain(|candidate| !candidate.starts_with(&prefix));
        });
        Ok(())
    }

    pub fn create_dir(path: &str) -> io::Result<()> {
        let key = normalize(path);
        if exists(&key) {
            return Err(io::Error::other(format!("path already exists: {path}")));
        }
        if let Some(parent) = parent_path(&key) {
            if parent != "/" && parent != "." {
                require_dir(&parent)?;
            }
        }
        DIRS.with(|dirs| {
            dirs.borrow_mut().insert(key);
        });
        Ok(())
    }

    pub fn create_dir_all(path: &str) -> io::Result<()> {
        let key = normalize(path);
        if key == "/" || key == "." {
            return Ok(());
        }
        let mut current = String::new();
        if key.starts_with('/') {
            current.push('/');
        }
        for part in key.split('/').filter(|part| !part.is_empty()) {
            if current.is_empty() {
                current.push_str(part);
            } else if current == "/" {
                current.push_str(part);
            } else {
                current.push('/');
                current.push_str(part);
            }
            if is_file(&current) {
                return Err(io::Error::other(format!("path is a file: {current}")));
            }
            if current != key {
                DIRS.with(|dirs| {
                    dirs.borrow_mut().insert(current.clone());
                });
            }
        }
        DIRS.with(|dirs| {
            dirs.borrow_mut().insert(key);
        });
        Ok(())
    }

    pub fn list_dir(path: &str) -> io::Result<Vec<String>> {
        require_dir(path)?;
        let key = normalize(path);
        let prefix = prefix_for(&key);
        let mut names = HashSet::new();
        FILES.with(|files| {
            for candidate in files.borrow().keys() {
                if let Some(rest) = candidate.strip_prefix(&prefix) {
                    if let Some(name) = rest.split('/').next() {
                        if !name.is_empty() {
                            names.insert(name.to_string());
                        }
                    }
                }
            }
        });
        DIRS.with(|dirs| {
            for candidate in dirs.borrow().iter() {
                if let Some(rest) = candidate.strip_prefix(&prefix) {
                    if let Some(name) = rest.split('/').next() {
                        if !name.is_empty() {
                            names.insert(name.to_string());
                        }
                    }
                }
            }
        });
        let mut names: Vec<String> = names.into_iter().collect();
        names.sort();
        Ok(names)
    }

    pub fn walk_dir(path: &str) -> io::Result<Vec<String>> {
        require_dir(path)?;
        let key = normalize(path);
        let prefix = prefix_for(&key);
        let mut out = HashSet::new();
        FILES.with(|files| {
            for candidate in files.borrow().keys() {
                if let Some(rest) = candidate.strip_prefix(&prefix) {
                    if !rest.is_empty() {
                        out.insert(rest.to_string());
                    }
                }
            }
        });
        DIRS.with(|dirs| {
            for candidate in dirs.borrow().iter() {
                if let Some(rest) = candidate.strip_prefix(&prefix) {
                    if !rest.is_empty() {
                        out.insert(rest.to_string());
                    }
                }
            }
        });
        let mut out: Vec<String> = out.into_iter().collect();
        out.sort();
        Ok(out)
    }

    pub fn file_size(path: &str) -> io::Result<u64> {
        let key = normalize(path);
        FILES.with(|files| {
            files
                .borrow()
                .get(&key)
                .map(|bytes| bytes.len() as u64)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("no such file or directory: {path}"),
                    )
                })
        })
    }

    pub fn modified_millis(path: &str) -> io::Result<u64> {
        if exists(path) {
            Ok(0)
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such file or directory: {path}"),
            ))
        }
    }

    pub fn is_read_only(_path: &str) -> bool {
        false
    }

    pub fn set_read_only(path: &str, read_only: bool) -> io::Result<()> {
        if is_file(path) && !read_only {
            Ok(())
        } else if !exists(path) {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no such file or directory: {path}"),
            ))
        } else {
            Err(io::Error::other(
                "permissions are not available in this sandbox",
            ))
        }
    }

    pub fn reset(seed: &[(&str, &str)]) {
        FILES.with(|files| {
            let mut map = files.borrow_mut();
            map.clear();
            for (path, text) in seed {
                map.insert(normalize(path), text.as_bytes().to_vec());
            }
        });
        DIRS.with(|dirs| {
            let mut dirs = dirs.borrow_mut();
            dirs.clear();
            // Scratch directories available to the browser playground.
            dirs.insert("target".to_string());
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(target_arch = "wasm32")]
pub use wasm::*;
