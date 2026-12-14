//! Stable external-command plugins for the Morrow CLI.
//!
//! A plugin is a directory with `plugin.toml` and an executable entry. The CLI
//! never loads plugin code into its process: it checks a small manifest, checks
//! the declared permissions, and starts the entry as a child process. There is
//! no shell, so arguments cannot be re-interpreted by an interpreter.
//!
//! The permission list is an explicit CLI check. It is **not** an operating
//! system sandbox: a plugin runs with the authority of the user who started it.
//! Keep that in mind when granting `project-write`, `network` or `process`.
//!
//! Installation only copies files. It never executes the plugin.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// The one plugin API this CLI implements. Plugins must declare this number.
pub const API_VERSION: u32 = 1;
pub const PLUGIN_MANIFEST: &str = "plugin.toml";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    pub api: u32,
    /// A relative path inside the plugin directory.
    pub entry: PathBuf,
    pub description: String,
    pub permissions: Vec<String>,
    /// The directory that contains `plugin.toml` and the entry.
    pub home: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    Io(String),
    Manifest(String),
    Conflict {
        name: String,
        first: PathBuf,
        second: PathBuf,
    },
    PermissionDenied(Vec<String>),
    ApiMismatch {
        required: u32,
        cli: u32,
    },
    NotFound(String),
    AlreadyInstalled(PathBuf),
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PluginError::Io(message) => write!(f, "{message}"),
            PluginError::Manifest(message) => write!(f, "invalid plugin manifest: {message}"),
            PluginError::Conflict {
                name,
                first,
                second,
            } => write!(
                f,
                "plugin `{name}` is installed twice: `{}` and `{}`",
                first.display(),
                second.display()
            ),
            PluginError::PermissionDenied(missing) => write!(
                f,
                "plugin needs permission(s) that were not granted: {}",
                missing.join(", ")
            ),
            PluginError::ApiMismatch { required, cli } => write!(
                f,
                "plugin requires CLI API {required}, but this morrow implements API {cli}"
            ),
            PluginError::NotFound(message) => write!(f, "{message}"),
            PluginError::AlreadyInstalled(path) => {
                write!(f, "plugin is already installed at `{}`", path.display())
            }
        }
    }
}

impl std::error::Error for PluginError {}

impl From<std::io::Error> for PluginError {
    fn from(error: std::io::Error) -> Self {
        PluginError::Io(error.to_string())
    }
}

type PResult<T> = Result<T, PluginError>;

// ---------------------------------------------------------------------------
// Manifest parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct RawManifest {
    name: Option<String>,
    version: Option<String>,
    api: Option<u32>,
    entry: Option<String>,
    description: Option<String>,
    permissions: Vec<String>,
}

/// Parse the small TOML subset used by `plugin.toml`. Unknown sections and
/// unknown keys are ignored so a future metadata section does not break an old
/// CLI. Duplicate keys and malformed values are errors.
fn parse_manifest(text: &str) -> PResult<RawManifest> {
    let mut raw = RawManifest::default();
    let mut in_plugin = false;
    let mut seen = BTreeSet::new();

    for (index, line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = strip_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(PluginError::Manifest(format!(
                    "line {line_number}: unclosed section header"
                )));
            }
            let section = line[1..line.len() - 1].trim();
            in_plugin = section == "plugin";
            continue;
        }
        if !in_plugin {
            continue;
        }
        let Some((key, value)) = split_key_value(line) else {
            return Err(PluginError::Manifest(format!(
                "line {line_number}: expected `key = value`"
            )));
        };
        let key = key.trim();
        if !seen.insert(key.to_string()) {
            return Err(PluginError::Manifest(format!(
                "line {line_number}: duplicate key `{key}`"
            )));
        }
        let value = value.trim();
        match key {
            "name" => raw.name = Some(parse_string(value, line_number)?),
            "version" => raw.version = Some(parse_string(value, line_number)?),
            "entry" => raw.entry = Some(parse_string(value, line_number)?),
            "description" => raw.description = Some(parse_string(value, line_number)?),
            "api" => {
                raw.api = Some(value.parse::<u32>().map_err(|_| {
                    PluginError::Manifest(format!("line {line_number}: `api` must be an integer"))
                })?)
            }
            "permissions" => raw.permissions = parse_string_array(value, line_number)?,
            _ => {}
        }
    }
    Ok(raw)
}

fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '#' {
            return &line[..index];
        }
    }
    line
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == '=' {
            return Some((&line[..index], &line[index + 1..]));
        }
    }
    None
}

fn parse_string(value: &str, line: usize) -> PResult<String> {
    if !value.starts_with('"') || !value.ends_with('"') || value.len() < 2 {
        return Err(PluginError::Manifest(format!(
            "line {line}: expected a quoted string"
        )));
    }
    let mut out = String::new();
    let mut chars = value[1..value.len() - 1].chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let Some(escaped) = chars.next() else {
            return Err(PluginError::Manifest(format!(
                "line {line}: string ends with a backslash"
            )));
        };
        match escaped {
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            other => {
                return Err(PluginError::Manifest(format!(
                    "line {line}: unsupported escape `\\{other}`"
                )))
            }
        }
    }
    Ok(out)
}

fn parse_string_array(value: &str, line: usize) -> PResult<Vec<String>> {
    if !value.starts_with('[') || !value.ends_with(']') {
        return Err(PluginError::Manifest(format!(
            "line {line}: expected an array of strings"
        )));
    }
    let inner = &value[1..value.len() - 1];
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in inner.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if ch == '"' {
            in_string = true;
        } else if ch == ',' {
            let item = inner[start..index].trim();
            if !item.is_empty() {
                items.push(parse_string(item, line)?);
            }
            start = index + ch.len_utf8();
        }
    }
    let item = inner[start..].trim();
    if !item.is_empty() {
        items.push(parse_string(item, line)?);
    }
    Ok(items)
}

fn validate_name(name: &str) -> PResult<()> {
    if name.is_empty()
        || name.starts_with('.')
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(PluginError::Manifest(format!(
            "invalid plugin name `{name}`; use letters, digits, `_`, `-` or `.`"
        )));
    }
    Ok(())
}

fn validate_entry(entry: &str) -> PResult<PathBuf> {
    if entry.is_empty() {
        return Err(PluginError::Manifest("`entry` cannot be empty".into()));
    }
    if entry.split(['/', '\\']).any(|part| part == "..") {
        return Err(PluginError::Manifest(format!(
            "`entry` must stay inside the plugin directory: `{entry}`"
        )));
    }
    let path = PathBuf::from(entry);
    if path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::RootDir | Component::Prefix(_)))
    {
        return Err(PluginError::Manifest(format!(
            "`entry` must be relative: `{entry}`"
        )));
    }
    Ok(path)
}

fn validate_permissions(permissions: &[String]) -> PResult<Vec<String>> {
    let mut unique = BTreeSet::new();
    for permission in permissions {
        if permission.is_empty()
            || !permission
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
        {
            return Err(PluginError::Manifest(format!(
                "invalid permission `{permission}`"
            )));
        }
        unique.insert(permission.clone());
    }
    Ok(unique.into_iter().collect())
}

fn load_plugin_dir(directory: &Path) -> PResult<Plugin> {
    let manifest_path = directory.join(PLUGIN_MANIFEST);
    let text = fs::read_to_string(&manifest_path).map_err(|error| {
        PluginError::Manifest(format!(
            "cannot read `{}`: {error}",
            manifest_path.display()
        ))
    })?;
    let raw = parse_manifest(&text)?;
    let name = raw.name.ok_or_else(|| {
        PluginError::Manifest(format!("{}: missing `name`", manifest_path.display()))
    })?;
    validate_name(&name)?;
    let api = raw.api.ok_or_else(|| {
        PluginError::Manifest(format!("{}: missing `api`", manifest_path.display()))
    })?;
    let entry = validate_entry(&raw.entry.ok_or_else(|| {
        PluginError::Manifest(format!("{}: missing `entry`", manifest_path.display()))
    })?)?;
    let permissions = validate_permissions(&raw.permissions)?;
    let canonical = directory.canonicalize().map_err(|error| {
        PluginError::Manifest(format!("cannot resolve plugin directory: {error}"))
    })?;
    let entry_path = canonical.join(&entry);
    if !entry_path.is_file() {
        return Err(PluginError::Manifest(format!(
            "entry `{}` does not exist or is not a file",
            entry_path.display()
        )));
    }
    Ok(Plugin {
        name,
        version: raw.version.unwrap_or_else(|| "0.0.0".to_string()),
        api,
        entry,
        description: raw.description.unwrap_or_default(),
        permissions,
        home: canonical,
    })
}

// ---------------------------------------------------------------------------
// Discovery and installation
// ---------------------------------------------------------------------------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
}

fn plugin_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(paths) = std::env::var_os("MORROW_PLUGIN_HOME") {
        roots.extend(std::env::split_paths(&paths));
    }
    if let Some(home) = home_dir() {
        roots.push(home.join(".morrow").join("plugins"));
    }
    if let Ok(current) = std::env::current_dir() {
        roots.push(current.join(".morrow").join("plugins"));
    }
    roots
}

/// Find every installed plugin. A name may appear only once. The same
/// canonical directory seen through two roots is not a conflict.
pub fn discover() -> Result<Vec<Plugin>, PluginError> {
    let mut seen_paths = HashSet::new();
    let mut by_name: BTreeMap<String, Plugin> = BTreeMap::new();
    for root in plugin_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_dir())
            .collect();
        children.sort();
        for child in children {
            if !child.join(PLUGIN_MANIFEST).is_file() {
                continue;
            }
            let canonical = child.canonicalize().unwrap_or_else(|_| child.to_path_buf());
            if !seen_paths.insert(canonical) {
                continue;
            }
            let plugin = load_plugin_dir(&child)?;
            if let Some(existing) = by_name.get(&plugin.name) {
                return Err(PluginError::Conflict {
                    name: plugin.name,
                    first: existing.home.clone(),
                    second: plugin.home,
                });
            }
            by_name.insert(plugin.name.clone(), plugin);
        }
    }
    Ok(by_name.into_values().collect())
}

pub fn find<'a>(plugins: &'a [Plugin], name: &str) -> Option<&'a Plugin> {
    plugins.iter().find(|plugin| plugin.name == name)
}

pub fn installed_home() -> Result<PathBuf, PluginError> {
    if let Some(paths) = std::env::var_os("MORROW_PLUGIN_HOME") {
        if let Some(first) = std::env::split_paths(&paths).next() {
            return Ok(first);
        }
    }
    let home = home_dir().ok_or_else(|| {
        PluginError::Io("cannot find a home directory; set MORROW_PLUGIN_HOME".into())
    })?;
    Ok(home.join(".morrow").join("plugins"))
}

pub fn install(source_dir: &Path) -> Result<Plugin, PluginError> {
    install_with(source_dir, false)
}

/// Copy a plugin directory into the plugin home. Nothing is executed.
pub fn install_with(source_dir: &Path, force: bool) -> Result<Plugin, PluginError> {
    let plugin = load_plugin_dir(source_dir)?;
    let source = plugin
        .home
        .canonicalize()
        .map_err(|error| PluginError::Io(error.to_string()))?;
    let home = installed_home()?;
    fs::create_dir_all(&home)?;
    let destination = home.join(&plugin.name);
    let absolute_destination = if destination.is_absolute() {
        destination.clone()
    } else {
        std::env::current_dir()?.join(&destination)
    };
    if absolute_destination == source || source.starts_with(&absolute_destination) {
        return Err(PluginError::Manifest(
            "the plugin source is the installation destination".into(),
        ));
    }
    if destination.exists() && !force {
        return Err(PluginError::AlreadyInstalled(destination));
    }

    // Copy to a sibling first. A failed copy leaves an existing installation
    // untouched; only a complete copy replaces it.
    let temporary = home.join(format!(".{}.tmp-{}", plugin.name, std::process::id()));
    if temporary.exists() {
        fs::remove_dir_all(&temporary)?;
    }
    if let Err(error) = copy_tree(&source, &temporary) {
        let _ = fs::remove_dir_all(&temporary);
        return Err(error);
    }
    if destination.exists() {
        fs::remove_dir_all(&destination)?;
    }
    fs::rename(&temporary, &destination)?;

    let installed = load_plugin_dir(&destination)?;
    if installed.name != plugin.name {
        return Err(PluginError::Manifest(format!(
            "installed manifest name changed from `{}` to `{}`",
            plugin.name, installed.name
        )));
    }
    Ok(installed)
}

fn copy_tree(source: &Path, destination: &Path) -> PResult<()> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        return Err(PluginError::Manifest(format!(
            "plugin contains a symbolic link: `{}`; links are refused",
            source.display()
        )));
    }
    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        let mut children: Vec<PathBuf> = fs::read_dir(source)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        children.sort();
        for child in children {
            let name = child
                .file_name()
                .ok_or_else(|| PluginError::Io("invalid plugin path".into()))?;
            copy_tree(&child, &destination.join(name))?;
        }
        fs::set_permissions(destination, metadata.permissions())?;
        return Ok(());
    }
    if metadata.is_file() {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
        fs::set_permissions(destination, metadata.permissions())?;
        return Ok(());
    }
    Err(PluginError::Manifest(format!(
        "unsupported file type in plugin: `{}`",
        source.display()
    )))
}

pub fn remove(name: &str) -> Result<(), PluginError> {
    validate_name(name)?;
    let destination = installed_home()?.join(name);
    if !destination.exists() {
        return Err(PluginError::NotFound(format!(
            "plugin `{name}` is not installed"
        )));
    }
    fs::remove_dir_all(&destination)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Execution and help
// ---------------------------------------------------------------------------

/// Run a plugin as a child process. These permission checks are explicit CLI
/// checks, not an OS sandbox; the plugin runs with the current user's authority.
pub fn run(
    plugin: &Plugin,
    args: &[String],
    project_dir: &Path,
    granted: &[String],
) -> Result<i32, PluginError> {
    if plugin.api != API_VERSION {
        return Err(PluginError::ApiMismatch {
            required: plugin.api,
            cli: API_VERSION,
        });
    }
    let granted: BTreeSet<&str> = granted.iter().map(String::as_str).collect();
    let missing: Vec<String> = plugin
        .permissions
        .iter()
        .filter(|permission| !granted.contains(permission.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(PluginError::PermissionDenied(missing));
    }
    if !project_dir.is_dir() {
        return Err(PluginError::Io(format!(
            "project directory `{}` does not exist",
            project_dir.display()
        )));
    }
    let entry = plugin.home.join(&plugin.entry);
    let canonical_home = plugin.home.canonicalize().map_err(|error| {
        PluginError::Io(format!(
            "cannot resolve plugin home `{}`: {error}",
            plugin.home.display()
        ))
    })?;
    let canonical_entry = entry.canonicalize().map_err(|error| {
        PluginError::Io(format!(
            "cannot resolve plugin entry `{}`: {error}",
            entry.display()
        ))
    })?;
    if !canonical_entry.starts_with(&canonical_home) {
        return Err(PluginError::Manifest(
            "plugin entry resolves outside the plugin directory".into(),
        ));
    }
    let permission_list = plugin.permissions.join(",");
    let status = Command::new(&canonical_entry)
        .args(args)
        .current_dir(project_dir)
        .env("MORROW_PLUGIN_API", API_VERSION.to_string())
        .env("MORROW_PLUGIN_NAME", &plugin.name)
        .env("MORROW_PROJECT_DIR", project_dir)
        .env("MORROW_PERMISSIONS", permission_list)
        .status()
        .map_err(|error| {
            PluginError::Io(format!(
                "cannot run plugin `{}` at `{}`: {error}",
                plugin.name,
                canonical_entry.display()
            ))
        })?;
    Ok(status.code().unwrap_or(-1))
}

/// Lines for `morrow help`. One summary line and one usage line per plugin.
pub fn help_lines(plugins: &[Plugin]) -> Vec<String> {
    let mut lines = Vec::new();
    for plugin in plugins {
        let description = if plugin.description.is_empty() {
            "(no description)"
        } else {
            &plugin.description
        };
        lines.push(format!("  {:<16} {}", plugin.name, description));
        lines.push(format!("  {:<16} morrow {} [args...]", "", plugin.name));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{SystemTime, UNIX_EPOCH};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct Temp {
        path: PathBuf,
    }

    impl Temp {
        fn new(name: &str) -> Temp {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "morrow-plugin-test-{name}-{}-{stamp}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Temp { path }
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct EnvGuard {
        old_home: Option<std::ffi::OsString>,
        old_plugin_home: Option<std::ffi::OsString>,
        old_cwd: PathBuf,
        _lock: MutexGuard<'static, ()>,
    }

    impl EnvGuard {
        fn new(home: &Path, plugin_home: &Path, cwd: &Path) -> EnvGuard {
            let lock = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
            let old_home = std::env::var_os("HOME");
            let old_plugin_home = std::env::var_os("MORROW_PLUGIN_HOME");
            let old_cwd = std::env::current_dir().unwrap();
            std::env::set_var("HOME", home);
            std::env::set_var("MORROW_PLUGIN_HOME", plugin_home);
            std::env::set_current_dir(cwd).unwrap();
            EnvGuard {
                old_home,
                old_plugin_home,
                old_cwd,
                _lock: lock,
            }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.old_cwd);
            match &self.old_home {
                Some(value) => std::env::set_var("HOME", value),
                None => std::env::remove_var("HOME"),
            }
            match &self.old_plugin_home {
                Some(value) => std::env::set_var("MORROW_PLUGIN_HOME", value),
                None => std::env::remove_var("MORROW_PLUGIN_HOME"),
            }
        }
    }

    #[cfg(unix)]
    fn write_script(directory: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = directory.join(name);
        fs::write(&path, body).unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).unwrap();
        path
    }

    fn make_plugin(
        root: &Path,
        name: &str,
        entry: &str,
        api: u32,
        permissions: &[&str],
    ) -> PathBuf {
        let directory = root.join(name);
        fs::create_dir_all(&directory).unwrap();
        let list = permissions
            .iter()
            .map(|permission| format!("\"{permission}\""))
            .collect::<Vec<_>>()
            .join(", ");
        fs::write(
            directory.join(PLUGIN_MANIFEST),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"0.1.0\"\napi = {api}\nentry = \"{entry}\"\ndescription = \"test plugin\"\npermissions = [{list}]\n"
            ),
        )
        .unwrap();
        fs::write(directory.join(entry), "not executed").unwrap();
        directory
    }

    #[test]
    fn parses_manifest_and_documents() {
        let raw = parse_manifest(
            "# comment\n[plugin]\nname = \"demo\"\nversion = \"1.2.3\"\napi = 1\nentry = \"bin/demo\"\ndescription = \"A demo\"\npermissions = [\"project-read\", \"project-write\"]\n[other]\nignored = true\n",
        )
        .unwrap();
        assert_eq!(raw.name.as_deref(), Some("demo"));
        assert_eq!(raw.api, Some(1));
        assert_eq!(raw.permissions, vec!["project-read", "project-write"]);
    }

    #[test]
    fn rejects_traversal_and_absolute_entries() {
        assert!(validate_entry("../outside").is_err());
        assert!(validate_entry("bin/../../outside").is_err());
        assert!(validate_entry("/bin/demo").is_err());
        assert!(validate_entry("bin/demo").is_ok());
    }

    #[test]
    fn rejects_duplicate_manifest_keys() {
        let error = parse_manifest("[plugin]\nname = \"a\"\nname = \"b\"\n").unwrap_err();
        assert!(error.to_string().contains("duplicate key"));
    }

    #[test]
    fn discovers_sorted_plugins() {
        let base = Temp::new("discover");
        let home = base.path.join("home");
        let roots = base.path.join("roots");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&roots).unwrap();
        fs::create_dir_all(&project).unwrap();
        make_plugin(&roots, "zeta", "run", 1, &[]);
        make_plugin(&roots, "alpha", "run", 1, &[]);
        let _guard = EnvGuard::new(&home, &roots, &project);
        let plugins = discover().unwrap();
        let names: Vec<&str> = plugins.iter().map(|plugin| plugin.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "zeta"]);
    }

    #[test]
    fn reports_conflicting_names() {
        let base = Temp::new("conflict");
        let home = base.path.join("home");
        let first = base.path.join("first");
        let second = base.path.join("second");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        make_plugin(&first, "demo", "run", 1, &[]);
        make_plugin(&second, "demo", "run", 1, &[]);
        let roots = format!("{}:{}", first.display(), second.display());
        let _guard = EnvGuard::new(&home, Path::new(&roots), &project);
        let result = discover();
        assert!(matches!(result, Err(PluginError::Conflict { .. })));
    }

    #[test]
    fn install_copies_without_running_and_force_replaces() {
        let base = Temp::new("install");
        let home = base.path.join("home");
        let install_root = base.path.join("installed");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let source = base.path.join("source");
        make_plugin(&base.path, "demo", "run", 1, &[]);
        fs::rename(base.path.join("demo"), &source).unwrap();
        let _guard = EnvGuard::new(&home, &install_root, &project);
        let plugin = install(&source).unwrap();
        assert_eq!(plugin.name, "demo");
        assert!(plugin.home.join("run").is_file());
        assert!(install(&source).is_err());
        let again = install_with(&source, true).unwrap();
        assert_eq!(again.name, "demo");
        assert!(installed_home().unwrap().join("demo").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn install_does_not_execute_the_entry() {
        use std::os::unix::fs::PermissionsExt;
        let base = Temp::new("no-exec-install");
        let home = base.path.join("home");
        let install_root = base.path.join("installed");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let source = base.path.join("plugin");
        fs::create_dir_all(&source).unwrap();
        let marker = base.path.join("marker");
        let script = write_script(
            &source,
            "run",
            &format!(
                "#!/bin/sh\ntouch '{}'\n",
                marker.display().to_string().replace('\'', "'\\''")
            ),
        );
        assert!(script.is_file());
        let mut permissions = fs::metadata(&script).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&script, permissions).unwrap();
        fs::write(
            source.join(PLUGIN_MANIFEST),
            "[plugin]\nname = \"quiet\"\nversion = \"0.1.0\"\napi = 1\nentry = \"run\"\n",
        )
        .unwrap();
        let _guard = EnvGuard::new(&home, &install_root, &project);
        install(&source).unwrap();
        assert!(!marker.exists(), "installation must not execute the plugin");
    }

    #[cfg(unix)]
    #[test]
    fn runs_with_args_and_environment_and_checks_permissions() {
        let base = Temp::new("run");
        let home = base.path.join("home");
        let install_root = base.path.join("installed");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let source = base.path.join("plugin");
        fs::create_dir_all(&source).unwrap();
        let capture = base.path.join("captured.txt");
        write_script(
            &source,
            "run",
            &format!(
                "#!/bin/sh\nprintf '%s|%s|%s|%s' \"$MORROW_PLUGIN_API\" \"$MORROW_PLUGIN_NAME\" \"$MORROW_PERMISSIONS\" \"$1\" > '{}'\nexit 7\n",
                capture.display().to_string().replace('\'', "'\\''")
            ),
        );
        fs::write(
            source.join(PLUGIN_MANIFEST),
            "[plugin]\nname = \"echo\"\nversion = \"0.1.0\"\napi = 1\nentry = \"run\"\npermissions = [\"project-read\"]\n",
        )
        .unwrap();
        let _guard = EnvGuard::new(&home, &install_root, &project);
        let plugin = install(&source).unwrap();
        let missing = run(&plugin, &[], &project, &[]).unwrap_err();
        assert!(matches!(missing, PluginError::PermissionDenied(_)));

        let code = run(
            &plugin,
            &["build".to_string()],
            &project,
            &["project-read".to_string()],
        )
        .unwrap();
        assert_eq!(code, 7);
        assert_eq!(
            fs::read_to_string(&capture).unwrap(),
            "1|echo|project-read|build"
        );
    }

    #[test]
    fn rejects_api_mismatch_before_execution() {
        let base = Temp::new("api");
        let home = base.path.join("home");
        let install_root = base.path.join("installed");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let source = base.path.join("plugin");
        make_plugin(&base.path, "future", "run", 2, &[]);
        fs::rename(base.path.join("future"), &source).unwrap();
        let _guard = EnvGuard::new(&home, &install_root, &project);
        let plugin = install(&source).unwrap();
        let error = run(&plugin, &[], &project, &[]).unwrap_err();
        assert!(matches!(
            error,
            PluginError::ApiMismatch {
                required: 2,
                cli: 1
            }
        ));
    }

    #[test]
    fn help_lists_each_plugin_once() {
        let base = Temp::new("help");
        let home = base.path.join("home");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let _guard = EnvGuard::new(&home, &base.path, &project);
        let plugin = install(&make_plugin(&base.path.join("src"), "demo", "run", 1, &[]));
        let plugin = plugin.unwrap();
        let lines = help_lines(&[plugin]);
        assert!(lines.iter().any(|line| line.contains("demo")));
        assert!(lines.iter().any(|line| line.contains("morrow demo")));
    }

    #[test]
    fn install_refuses_symlinks() {
        let base = Temp::new("symlink");
        let home = base.path.join("home");
        let project = base.path.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let source = base.path.join("source");
        make_plugin(&base.path, "linked", "run", 1, &[]);
        fs::rename(base.path.join("linked"), &source).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("run", source.join("alias")).unwrap();
        let _guard = EnvGuard::new(&home, &base.path.join("installed"), &project);
        #[cfg(unix)]
        assert!(install(&source).is_err());
    }
}
