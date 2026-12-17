use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::PackageError;

pub const MANIFEST_FILE: &str = "morrow.toml";
pub const PLUGIN_MANIFEST_FILE: &str = "plugin.toml";
pub const PLUGIN_API_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectType {
    Application,
    Library,
    NativeLibrary,
    Toolchain,
}

impl ProjectType {
    pub fn parse(text: &str) -> Result<Self, PackageError> {
        match text {
            "application" | "app" | "executable" | "bin" => Ok(ProjectType::Application),
            "library" | "lib" | "morrow-library" => Ok(ProjectType::Library),
            "native-library" | "native" | "c-library" => Ok(ProjectType::NativeLibrary),
            "toolchain" | "tool" | "plugin" | "development-dependency" => {
                Ok(ProjectType::Toolchain)
            }
            other => Err(PackageError::Invalid(format!(
                "unknown package kind `{other}`; use application, library, native-library or toolchain"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ProjectType::Application => "application",
            ProjectType::Library => "library",
            ProjectType::NativeLibrary => "native-library",
            ProjectType::Toolchain => "toolchain",
        }
    }
}

impl std::fmt::Display for ProjectType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Default for ProjectType {
    fn default() -> Self {
        ProjectType::Application
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub kind: ProjectType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
    /// Private packages are visible only to their owners and collaborators on a
    /// registry. The archive itself has no enforcement; the registry does.
    #[serde(default)]
    pub private: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DependencyRepresentation {
    Nested,
    Extracted,
}

impl Default for DependencyRepresentation {
    fn default() -> Self {
        DependencyRepresentation::Nested
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DependencySpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Git revision (full or short commit hash). Pinned in `morrow.lock`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub representation: DependencyRepresentation,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PackageManifest {
    pub package: PackageInfo,
    #[serde(default)]
    pub dependencies: BTreeMap<String, DependencySpec>,
    #[serde(default)]
    pub dev_dependencies: BTreeMap<String, DependencySpec>,
    #[serde(default)]
    pub plugin_grants: Vec<String>,
    #[serde(skip)]
    pub raw: toml::Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub api: u32,
    pub entry: PathBuf,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

impl PluginManifest {
    pub fn load(path: &Path) -> Result<Self, PackageError> {
        let path = if path.is_dir() {
            path.join(PLUGIN_MANIFEST_FILE)
        } else {
            path.to_path_buf()
        };
        let text = std::fs::read_to_string(&path).map_err(|error| {
            PackageError::Invalid(format!(
                "cannot read plugin manifest `{}`: {error}",
                path.display()
            ))
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, PackageError> {
        let value: toml::Value = toml::from_str(text)?;
        let table = value
            .get("plugin")
            .and_then(toml::Value::as_table)
            .unwrap_or_else(|| value.as_table().expect("TOML document is a table"));
        let name = string_field(table, "name")?;
        validate_name(&name)?;
        let version = string_field(table, "version")?;
        let api = table
            .get("api")
            .and_then(toml::Value::as_integer)
            .ok_or_else(|| {
                PackageError::Invalid("plugin manifest needs an integer `api`".into())
            })?;
        if api <= 0 {
            return Err(PackageError::Invalid(
                "plugin `api` must be positive".into(),
            ));
        }
        let entry = PathBuf::from(string_field(table, "entry")?);
        validate_relative_path(&entry.to_string_lossy(), "plugin entry")?;
        let description = table
            .get("description")
            .and_then(toml::Value::as_str)
            .map(str::to_string);
        let permissions = table
            .get("permissions")
            .and_then(toml::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        for permission in &permissions {
            if !matches!(
                permission.as_str(),
                "project-read" | "project-write" | "network" | "execute"
            ) {
                return Err(PackageError::Invalid(format!(
                    "unknown plugin permission `{permission}`"
                )));
            }
        }
        Ok(PluginManifest {
            name,
            version,
            api: api as u32,
            entry,
            description,
            permissions,
        })
    }
}

fn string_field(
    table: &toml::map::Map<String, toml::Value>,
    key: &str,
) -> Result<String, PackageError> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| PackageError::Invalid(format!("manifest needs a string `{key}`")))
}

impl PackageManifest {
    pub fn load(path: &Path) -> Result<Self, PackageError> {
        let path = if path.is_dir() {
            path.join(MANIFEST_FILE)
        } else {
            path.to_path_buf()
        };
        let text = std::fs::read_to_string(&path).map_err(|error| {
            PackageError::Invalid(format!(
                "cannot read package manifest `{}`: {error}",
                path.display()
            ))
        })?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, PackageError> {
        let raw: toml::Value = toml::from_str(text)?;
        let package_value = raw
            .get("package")
            .ok_or_else(|| PackageError::Invalid("manifest needs a `[package]` table".into()))?;
        let package: PackageInfo = package_value.clone().try_into().map_err(|error| {
            PackageError::Invalid(format!("invalid `[package]` table: {error}"))
        })?;
        validate_name(&package.name)?;
        if package.version.trim().is_empty() {
            return Err(PackageError::Invalid(
                "`package.version` must not be empty".into(),
            ));
        }
        crate::semver::Version::parse(&package.version).map_err(|error| {
            PackageError::Invalid(format!("`package.version` is not semver: {error}"))
        })?;
        let dependencies = parse_dependencies(raw.get("dependencies"))?;
        let dev_dependencies = parse_dependencies(
            raw.get("dev-dependencies")
                .or_else(|| raw.get("dev_dependencies")),
        )?;
        let plugin_grants = raw
            .get("plugins")
            .and_then(|plugins| plugins.get("grant"))
            .and_then(toml::Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default();
        parse_syntax_config(&raw)?;
        parse_oop_mode(&raw)?;
        Ok(PackageManifest {
            package,
            dependencies,
            dev_dependencies,
            plugin_grants,
            raw,
        })
    }

    /// Set a dependency and keep the rest of the manifest (resources,
    /// targets, plugin policy and unknown future sections) intact.
    pub fn set_dependency(
        &mut self,
        name: &str,
        spec: DependencySpec,
        dev: bool,
    ) -> Result<(), PackageError> {
        validate_name(name)?;
        if dev {
            self.dev_dependencies.insert(name.to_string(), spec);
        } else {
            self.dependencies.insert(name.to_string(), spec);
        }
        Ok(())
    }

    pub fn remove_dependency(&mut self, name: &str, dev: bool) -> bool {
        if dev {
            self.dev_dependencies.remove(name).is_some()
        } else {
            self.dependencies.remove(name).is_some()
        }
    }

    /// Parse and validate `[syntax]` and `[syntax.rules]` from the manifest.
    pub fn syntax_config(&self) -> Result<morrow_syntax::LeniencyConfig, PackageError> {
        parse_syntax_config(&self.raw)
    }

    /// Parse the project OOP organization mode from `[language] oop_mode`.
    /// Defaults to `hybrid`; accepts `project`, `file` and `hybrid`.
    pub fn oop_mode(&self) -> Result<morrow_syntax::OopMode, PackageError> {
        parse_oop_mode(&self.raw)
    }

    /// The project's pinned toolchain reference from `[toolchain] use = "..."`.
    pub fn toolchain_pin(&self) -> Option<String> {
        self.raw
            .get("toolchain")
            .and_then(|toolchain| toolchain.get("use"))
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    }

    /// Set or clear the project's toolchain pin, keeping the rest of the
    /// manifest intact.
    pub fn set_toolchain_pin(&mut self, value: Option<&str>) {
        let root = match &mut self.raw {
            toml::Value::Table(root) => root,
            other => {
                *other = toml::Value::Table(toml::map::Map::new());
                match other {
                    toml::Value::Table(root) => root,
                    _ => unreachable!(),
                }
            }
        };
        match value {
            Some(value) => {
                let toolchain = root
                    .entry("toolchain".to_string())
                    .or_insert_with(|| toml::Value::Table(toml::map::Map::new()));
                if let toml::Value::Table(table) = toolchain {
                    table.insert("use".into(), toml::Value::String(value.to_string()));
                }
            }
            None => {
                if let Some(toml::Value::Table(table)) = root.get_mut("toolchain") {
                    table.remove("use");
                    if table.is_empty() {
                        root.remove("toolchain");
                    }
                }
            }
        }
    }

    pub fn to_toml_string(&self) -> Result<String, PackageError> {
        // Start from the original document so custom sections survive a
        // dependency edit. Known fields are refreshed from the typed view.
        // `[language] oop_mode` lives in `raw` and is preserved verbatim.
        let mut root = match &self.raw {
            toml::Value::Table(table) => table.clone(),
            _ => toml::map::Map::new(),
        };
        let mut package = toml::map::Map::new();
        package.insert(
            "name".into(),
            toml::Value::String(self.package.name.clone()),
        );
        package.insert(
            "version".into(),
            toml::Value::String(self.package.version.clone()),
        );
        package.insert(
            "kind".into(),
            toml::Value::String(self.package.kind.as_str().into()),
        );
        if let Some(edition) = &self.package.edition {
            package.insert("edition".into(), toml::Value::String(edition.clone()));
        }
        if let Some(description) = &self.package.description {
            package.insert(
                "description".into(),
                toml::Value::String(description.clone()),
            );
        }
        if let Some(license) = &self.package.license {
            package.insert("license".into(), toml::Value::String(license.clone()));
        }
        for (key, values) in [
            ("authors", &self.package.authors),
            ("keywords", &self.package.keywords),
            ("categories", &self.package.categories),
        ] {
            if !values.is_empty() {
                package.insert(
                    key.into(),
                    toml::Value::Array(
                        values
                            .iter()
                            .map(|value| toml::Value::String(value.clone()))
                            .collect(),
                    ),
                );
            }
        }
        for (key, value) in [
            ("homepage", &self.package.homepage),
            ("repository", &self.package.repository),
            ("documentation", &self.package.documentation),
        ] {
            if let Some(value) = value {
                package.insert(key.into(), toml::Value::String(value.clone()));
            }
        }
        if self.package.private {
            package.insert("private".into(), toml::Value::Boolean(true));
        }
        root.insert("package".into(), toml::Value::Table(package));
        if !self.dependencies.is_empty() {
            root.insert(
                "dependencies".into(),
                toml::Value::Table(dependencies_to_table(&self.dependencies)?),
            );
        } else {
            root.remove("dependencies");
        }
        if !self.dev_dependencies.is_empty() {
            root.insert(
                "dev-dependencies".into(),
                toml::Value::Table(dependencies_to_table(&self.dev_dependencies)?),
            );
        } else {
            root.remove("dev-dependencies");
        }
        if !self.plugin_grants.is_empty() {
            let mut plugins = root
                .get("plugins")
                .and_then(toml::Value::as_table)
                .cloned()
                .unwrap_or_default();
            plugins.insert(
                "grant".into(),
                toml::Value::Array(
                    self.plugin_grants
                        .iter()
                        .map(|value| toml::Value::String(value.clone()))
                        .collect(),
                ),
            );
            root.insert("plugins".into(), toml::Value::Table(plugins));
        }
        toml::to_string(&toml::Value::Table(root)).map_err(|error| {
            PackageError::Invalid(format!("cannot serialize package manifest: {error}"))
        })
    }
}

fn parse_dependencies(
    value: Option<&toml::Value>,
) -> Result<BTreeMap<String, DependencySpec>, PackageError> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let table = value
        .as_table()
        .ok_or_else(|| PackageError::Invalid("dependencies must be a table".into()))?;
    let mut dependencies = BTreeMap::new();
    for (name, value) in table {
        validate_name(name)?;
        let spec = if let Some(version) = value.as_str() {
            DependencySpec {
                version: Some(version.to_string()),
                ..DependencySpec::default()
            }
        } else if let Some(table) = value.as_table() {
            let source_count = ["path", "git", "registry"]
                .iter()
                .filter(|key| table.contains_key(**key))
                .count();
            if source_count > 1 {
                return Err(PackageError::Invalid(format!(
                    "dependency `{name}` names more than one of path, git and registry"
                )));
            }
            let version = table
                .get("version")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            let path = table
                .get("path")
                .and_then(toml::Value::as_str)
                .map(PathBuf::from);
            let git = table
                .get("git")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            let registry = table
                .get("registry")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            let representation = match table.get("representation").and_then(toml::Value::as_str) {
                Some("nested" | "archive") | None => DependencyRepresentation::Nested,
                Some("extracted" | "directory") => DependencyRepresentation::Extracted,
                Some(other) => {
                    return Err(PackageError::Invalid(format!(
                        "dependency `{name}` has unknown representation `{other}`"
                    )))
                }
            };
            let rev = table
                .get("rev")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            let tag = table
                .get("tag")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            let branch = table
                .get("branch")
                .and_then(toml::Value::as_str)
                .map(str::to_string);
            if [&rev, &tag, &branch]
                .iter()
                .filter(|value| value.is_some())
                .count()
                > 1
            {
                return Err(PackageError::Invalid(format!(
                    "dependency `{name}` names more than one of rev, tag and branch"
                )));
            }
            if git.is_none() && (rev.is_some() || tag.is_some() || branch.is_some()) {
                return Err(PackageError::Invalid(format!(
                    "dependency `{name}` uses rev, tag or branch without `git`"
                )));
            }
            DependencySpec {
                version,
                path,
                git,
                registry,
                rev,
                tag,
                branch,
                representation,
            }
        } else {
            return Err(PackageError::Invalid(format!(
                "dependency `{name}` must be a version string or a table"
            )));
        };
        if spec.version.is_none()
            && spec.path.is_none()
            && spec.git.is_none()
            && spec.registry.is_none()
        {
            return Err(PackageError::Invalid(format!(
                "dependency `{name}` needs a version, path, git URL or registry"
            )));
        }
        dependencies.insert(name.clone(), spec);
    }
    Ok(dependencies)
}

fn dependencies_to_table(
    dependencies: &BTreeMap<String, DependencySpec>,
) -> Result<toml::map::Map<String, toml::Value>, PackageError> {
    let mut table = toml::map::Map::new();
    for (name, spec) in dependencies {
        let value = if spec.path.is_none()
            && spec.git.is_none()
            && spec.registry.is_none()
            && spec.representation == DependencyRepresentation::Nested
        {
            toml::Value::String(spec.version.clone().unwrap_or_default())
        } else {
            let mut entry = toml::map::Map::new();
            if let Some(version) = &spec.version {
                entry.insert("version".into(), toml::Value::String(version.clone()));
            }
            if let Some(path) = &spec.path {
                entry.insert(
                    "path".into(),
                    toml::Value::String(path.to_string_lossy().to_string()),
                );
            }
            if let Some(git) = &spec.git {
                entry.insert("git".into(), toml::Value::String(git.clone()));
            }
            if let Some(registry) = &spec.registry {
                entry.insert("registry".into(), toml::Value::String(registry.clone()));
            }
            for (key, value) in [
                ("rev", &spec.rev),
                ("tag", &spec.tag),
                ("branch", &spec.branch),
            ] {
                if let Some(value) = value {
                    entry.insert(key.into(), toml::Value::String(value.clone()));
                }
            }
            entry.insert(
                "representation".into(),
                toml::Value::String(
                    match spec.representation {
                        DependencyRepresentation::Nested => "nested",
                        DependencyRepresentation::Extracted => "extracted",
                    }
                    .into(),
                ),
            );
            toml::Value::Table(entry)
        };
        table.insert(name.clone(), value);
    }
    Ok(table)
}

pub fn validate_name(name: &str) -> Result<(), PackageError> {
    crate::identity::validate_package_id(name)
        .map(|_| ())
        .map_err(|error| PackageError::Invalid(error.to_string()))
}

fn parse_oop_mode(raw: &toml::Value) -> Result<morrow_syntax::OopMode, PackageError> {
    let Some(language) = raw.get("language") else {
        return Ok(morrow_syntax::OopMode::default());
    };
    let table = language
        .as_table()
        .ok_or_else(|| PackageError::Invalid("`[language]` must be a table".into()))?;
    for key in table.keys() {
        if key != "oop_mode" {
            return Err(PackageError::Invalid(format!(
                "unknown `[language]` setting `{key}`; use oop_mode"
            )));
        }
    }
    let Some(value) = table.get("oop_mode") else {
        return Ok(morrow_syntax::OopMode::default());
    };
    let text = value
        .as_str()
        .ok_or_else(|| PackageError::Invalid("`language.oop_mode` must be a string".into()))?;
    morrow_syntax::OopMode::parse(text).ok_or_else(|| {
        PackageError::Invalid(format!(
            "unknown `language.oop_mode` value `{text}`; use \"project\", \"file\" or \"hybrid\""
        ))
    })
}

fn parse_syntax_config(raw: &toml::Value) -> Result<morrow_syntax::LeniencyConfig, PackageError> {
    use morrow_syntax::{LeniencyConfig, LeniencyProfile, RecoverableErrors};
    let mut config = LeniencyConfig::default();
    let Some(syntax) = raw.get("syntax") else {
        return Ok(config);
    };
    let table = syntax
        .as_table()
        .ok_or_else(|| PackageError::Invalid("`[syntax]` must be a table".into()))?;
    for key in table.keys() {
        if !matches!(key.as_str(), "leniency" | "rules") {
            return Err(PackageError::Invalid(format!(
                "unknown `[syntax]` setting `{key}`; use leniency or rules"
            )));
        }
    }
    if let Some(value) = table.get("leniency") {
        let text = value
            .as_str()
            .ok_or_else(|| PackageError::Invalid("`syntax.leniency` must be a string".into()))?;
        let profile = LeniencyProfile::parse(text).ok_or_else(|| {
            PackageError::Invalid(format!(
                "unknown leniency profile `{text}`; use strict, slight, lenient, dynamic or fault-tolerant"
            ))
        })?;
        config.set_profile(profile);
    }
    if let Some(rules) = table.get("rules") {
        let rules = rules
            .as_table()
            .ok_or_else(|| PackageError::Invalid("`[syntax.rules]` must be a table".into()))?;
        for (key, value) in rules {
            match key.as_str() {
                "implicit_casts" | "dynamic_values" => {
                    let flag = value.as_bool().ok_or_else(|| {
                        PackageError::Invalid(format!(
                            "`syntax.rules.{key}` must be true or false"
                        ))
                    })?;
                    if key == "implicit_casts" {
                        config.implicit_casts = Some(flag);
                    } else {
                        config.dynamic_values = Some(flag);
                    }
                }
                "recoverable_errors" => {
                    let text = value.as_str().ok_or_else(|| {
                        PackageError::Invalid(
                            "`syntax.rules.recoverable_errors` must be a string".into(),
                        )
                    })?;
                    config.recoverable_errors = Some(RecoverableErrors::parse(text).ok_or_else(
                        || {
                            PackageError::Invalid(format!(
                                "unknown recoverable_errors policy `{text}`; use explicit or isolated"
                            ))
                        },
                    )?);
                }
                other => {
                    return Err(PackageError::Invalid(format!(
                        "unknown `[syntax.rules]` option `{other}`; use implicit_casts, dynamic_values or recoverable_errors"
                    )))
                }
            }
        }
    }
    Ok(config)
}

pub fn validate_relative_path(path: &str, what: &str) -> Result<(), PackageError> {
    if path.is_empty() {
        return Err(PackageError::Invalid(format!("{what} path is empty")));
    }
    if path.contains('\0') {
        return Err(PackageError::Invalid(format!(
            "{what} path contains a NUL byte"
        )));
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Err(PackageError::Invalid(format!(
            "{what} path must be relative"
        )));
    }
    if path.contains('\\') {
        return Err(PackageError::Invalid(format!(
            "{what} path uses a backslash; use `/`"
        )));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." {
            return Err(PackageError::Invalid(format!(
                "{what} path has an empty or `.` segment: `{path}`"
            )));
        }
        if segment == ".." {
            return Err(PackageError::Invalid(format!(
                "{what} path contains `..`: `{path}`"
            )));
        }
    }
    Ok(())
}
