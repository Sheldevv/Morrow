//! End-to-end tests for official `@morrow` / `@morrowlang` package shorthand.
//! Each test runs the real `morrow` binary against a real local registry
//! directory of `.mpk` archives.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory =
        std::env::temp_dir().join(format!("morrow-ns-{}-{label}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn morrow(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", home)
        .env("HOME", home)
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .env_remove("MORROW_TOKEN")
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "morrow failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn app_project(root: &Path, manifest_extra: &str) {
    write(
        &root.join("morrow.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n{manifest_extra}"
        ),
    );
    write(&root.join("src/main.morrow"), "fn main() { print(1) }\n");
}

fn registry_package(registry: &Path, name: &str, version: &str) {
    let package_manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"{version}\"\nkind = \"library\"\ndescription = \"fixture for {name}\"\n"
    );
    let manifest = morrow_package::PackageManifest::parse(&package_manifest)
        .unwrap_or_else(|error| panic!("fixture manifest for {name}: {error}"));
    let mut builder = morrow_package::PackageBuilder::new(manifest);
    builder.add_bytes("bytecode/lib.mbc", b"stub".to_vec());
    let safe_name = name.replace('@', "").replace('/', "-");
    let path = registry.join(format!("{safe_name}-{version}.mpk"));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    builder.write(&path).unwrap();
}

#[test]
fn add_resolves_both_official_namespaces_and_preserves_explicit_names() {
    let base = temp_dir("add");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "@morrowlang/raylib", "1.2.0");
    registry_package(&registry, "@morrow/gui", "0.4.0");
    registry_package(&registry, "@acme/tool", "2.0.0");
    registry_package(&registry, "plainlib", "0.1.0");
    registry_package(&registry, "@morrow/conflict", "1.0.0");
    registry_package(&registry, "@morrowlang/conflict", "1.0.0");

    let app = base.join("app");
    app_project(&app, "");
    let registry_arg = registry.to_str().unwrap();

    ok(&morrow(
        &home,
        &app,
        &["add", "raylib", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("@morrowlang/raylib"), "{manifest}");
    assert!(!manifest.contains("\nraylib ="), "{manifest}");

    // Adding the fully qualified spelling refers to the same canonical package
    // and must not create a duplicate entry.
    ok(&morrow(
        &home,
        &app,
        &["add", "@morrowlang/raylib", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert_eq!(
        manifest.matches("@morrowlang/raylib").count(),
        1,
        "{manifest}"
    );

    ok(&morrow(
        &home,
        &app,
        &["add", "gui", "--registry", registry_arg],
    ));
    ok(&morrow(
        &home,
        &app,
        &["add", "@acme/tool", "--registry", registry_arg],
    ));
    ok(&morrow(
        &home,
        &app,
        &["add", "plainlib", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("@morrow/gui"), "{manifest}");
    assert!(manifest.contains("@acme/tool"), "{manifest}");
    assert!(manifest.contains("plainlib"), "{manifest}");

    // Both official namespaces contain `conflict`: shorthand is deterministic
    // ambiguity, not an arbitrary pick.
    let ambiguous = morrow(
        &home,
        &app,
        &["add", "conflict", "--registry", registry_arg],
    );
    assert_eq!(ambiguous.status.code(), Some(1));
    let message = err(&ambiguous);
    assert!(message.contains("ambiguous"), "{message}");
    assert!(message.contains("@morrow/conflict"), "{message}");
    assert!(message.contains("@morrowlang/conflict"), "{message}");
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(!manifest.contains("conflict"), "{manifest}");

    // An explicit namespace disambiguates and is never rewritten.
    ok(&morrow(
        &home,
        &app,
        &["add", "@morrowlang/conflict", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("@morrowlang/conflict"), "{manifest}");
    assert!(!manifest.contains("@morrow/conflict"), "{manifest}");

    ok(&morrow(&home, &app, &["install"]));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"@morrowlang/raylib\""), "{lock}");
    assert!(lock.contains("name = \"@morrow/gui\""), "{lock}");
    assert!(lock.contains("name = \"@acme/tool\""), "{lock}");
    assert!(lock.contains("name = \"plainlib\""), "{lock}");
    assert!(lock.contains("name = \"@morrowlang/conflict\""), "{lock}");
    assert_eq!(
        lock.matches("name = \"@morrowlang/raylib\"").count(),
        1,
        "{lock}"
    );
    // Qualified identities use safe cache filenames and never create a nested
    // publisher directory inside `.morrow/packages`.
    assert!(app
        .join(".morrow/packages/%40morrowlang%2Fraylib.mpk")
        .is_file());
    assert!(!app.join(".morrow/packages/@morrowlang").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn install_remove_update_search_info_download_and_tree_use_shorthand() {
    let base = temp_dir("ops");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "@morrowlang/raylib", "1.2.0");
    registry_package(&registry, "@morrow/gui", "0.4.0");

    // A manifest may spell a dependency with shorthand; install pins its
    // canonical identity in the lockfile and cache.
    let app = base.join("app");
    app_project(
        &app,
        "\n[dependencies]\nraylib = \"^1.2.0\"\n\"@morrow/gui\" = \"^0.4.0\"\n",
    );
    let registry_arg = registry.to_str().unwrap();
    ok(&morrow(
        &home,
        &app,
        &["install", "--registry", registry_arg],
    ));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"@morrowlang/raylib\""), "{lock}");
    assert!(lock.contains("name = \"@morrow/gui\""), "{lock}");
    assert!(!lock.contains("name = \"raylib\""), "{lock}");

    let tree = ok(&morrow(&home, &app, &["pkg", "tree", "--json"]));
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let names: Vec<&str> = tree["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"@morrowlang/raylib"), "{tree}");
    assert!(names.contains(&"@morrow/gui"), "{tree}");

    // Search, info and download accept shorthand and report canonical names.
    let searched = ok(&morrow(
        &home,
        &app,
        &["search", "raylib", "--registry", registry_arg],
    ));
    assert!(searched.contains("@morrowlang/raylib 1.2.0"), "{searched}");
    let searched_explicit = ok(&morrow(
        &home,
        &app,
        &["search", "@morrow/gui", "--registry", registry_arg],
    ));
    assert!(
        searched_explicit.contains("@morrow/gui 0.4.0"),
        "{searched_explicit}"
    );
    assert!(!searched_explicit.contains("raylib"), "{searched_explicit}");

    let info = ok(&morrow(
        &home,
        &app,
        &["pkg", "info", "raylib", "--registry", registry_arg],
    ));
    assert!(info.contains("name: @morrowlang/raylib"), "{info}");
    let info_version = ok(&morrow(
        &home,
        &app,
        &["pkg", "info", "gui@0.4.0", "--registry", registry_arg],
    ));
    assert!(info_version.contains("name: @morrow/gui"), "{info_version}");

    let downloaded = base.join("downloaded.mpk");
    let download = ok(&morrow(
        &home,
        &app,
        &[
            "pkg",
            "download",
            "raylib@1.2.0",
            "--registry",
            registry_arg,
            "-o",
            downloaded.to_str().unwrap(),
        ],
    ));
    assert!(download.contains("@morrowlang/raylib"), "{download}");
    assert!(downloaded.is_file());

    // Remove shorthand removes the exact manifest key and canonical lock entry.
    ok(&morrow(&home, &app, &["remove", "raylib"]));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(!manifest.contains("raylib"), "{manifest}");
    assert!(manifest.contains("@morrow/gui"), "{manifest}");
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(!lock.contains("@morrowlang/raylib"), "{lock}");
    assert!(lock.contains("@morrow/gui"), "{lock}");
    ok(&morrow(&home, &app, &["remove", "gui"]));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(!manifest.contains("@morrow/gui"), "{manifest}");

    // Update accepts shorthand and a package filter, writing the canonical key
    // and refreshing the lockfile.
    ok(&morrow(
        &home,
        &app,
        &["add", "raylib", "--registry", registry_arg],
    ));
    registry_package(&registry, "@morrowlang/raylib", "1.3.0");
    ok(&morrow(
        &home,
        &app,
        &["update", "raylib", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("@morrowlang/raylib"), "{manifest}");
    assert!(manifest.contains("^1.3.0"), "{manifest}");
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"@morrowlang/raylib\""), "{lock}");
    assert!(lock.contains("version = \"1.3.0\""), "{lock}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn install_rejects_duplicate_spellings_of_the_same_package() {
    let base = temp_dir("duplicate");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "@morrowlang/raylib", "1.2.0");
    let app = base.join("app");
    app_project(
        &app,
        "\n[dependencies]\nraylib = \"^1.2.0\"\n\"@morrowlang/raylib\" = \"^1.2.0\"\n",
    );
    let output = morrow(
        &home,
        &app,
        &["install", "--registry", registry.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(1));
    let message = err(&output);
    assert!(message.contains("both resolve to"), "{message}");
    assert!(message.contains("@morrowlang/raylib"), "{message}");
    let lock = app.join("morrow.lock");
    assert!(!lock.exists() || std::fs::read_to_string(&lock).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn explicit_missing_namespace_does_not_fall_back_to_legacy_name() {
    let base = temp_dir("fallback");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "raylib", "0.9.0");
    let app = base.join("app");
    app_project(&app, "");
    let registry_arg = registry.to_str().unwrap();

    // No official `raylib` exists, so the legacy unqualified package is used.
    ok(&morrow(
        &home,
        &app,
        &["add", "raylib", "--registry", registry_arg],
    ));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("raylib"), "{manifest}");

    // A missing explicit namespace is an error, never a silent rewrite to the
    // legacy package or to the other official namespace.
    for explicit in ["@morrow/raylib", "@morrowlang/raylib", "@other/raylib"] {
        let output = morrow(&home, &app, &["add", explicit, "--registry", registry_arg]);
        assert_eq!(output.status.code(), Some(1), "{explicit}");
        let message = err(&output);
        assert!(message.contains("not found"), "{explicit}: {message}");
        assert!(message.contains(explicit), "{explicit}: {message}");
    }
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(!manifest.contains("@morrow/"), "{manifest}");
    assert!(!manifest.contains("@morrowlang/"), "{manifest}");
    assert!(!manifest.contains("@other/"), "{manifest}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn existing_legacy_dependency_keeps_its_identity_when_official_package_appears() {
    let base = temp_dir("legacy-identity");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "raylib", "0.9.0");
    let app = base.join("app");
    app_project(&app, "\n[dependencies]\nraylib = \"^0.9.0\"\n");
    let registry_arg = registry.to_str().unwrap();
    ok(&morrow(
        &home,
        &app,
        &["install", "--registry", registry_arg],
    ));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"raylib\""), "{lock}");

    // An official package with the same short name appears later. The locked
    // legacy dependency must keep its identity and version.
    registry_package(&registry, "@morrowlang/raylib", "1.0.0");
    ok(&morrow(
        &home,
        &app,
        &["install", "--registry", registry_arg],
    ));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"raylib\""), "{lock}");
    assert!(lock.contains("version = \"0.9.0\""), "{lock}");
    assert!(!lock.contains("@morrowlang/raylib"), "{lock}");

    ok(&morrow(
        &home,
        &app,
        &["update", "raylib", "--registry", registry_arg],
    ));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("name = \"raylib\""), "{lock}");
    assert!(!lock.contains("@morrowlang/raylib"), "{lock}");

    // Re-adding the shorthand must report the identity conflict instead of
    // silently migrating the dependency to the official namespace.
    let conflict = morrow(&home, &app, &["add", "raylib", "--registry", registry_arg]);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(
        err(&conflict).contains("legacy unqualified identity"),
        "{}",
        err(&conflict)
    );
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("raylib"), "{manifest}");
    assert!(!manifest.contains("@morrowlang/raylib"), "{manifest}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn remove_reports_ambiguity_when_both_official_dependencies_exist() {
    let base = temp_dir("remove-ambiguous");
    let home = base.join("home");
    let registry = base.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    registry_package(&registry, "@morrow/conflict", "1.0.0");
    registry_package(&registry, "@morrowlang/conflict", "1.0.0");
    let app = base.join("app");
    app_project(
        &app,
        "\n[dependencies]\n\"@morrow/conflict\" = \"^1.0.0\"\n\"@morrowlang/conflict\" = \"^1.0.0\"\n",
    );
    let output = morrow(&home, &app, &["remove", "conflict"]);
    assert_eq!(output.status.code(), Some(1));
    let message = err(&output);
    assert!(message.contains("ambiguous"), "{message}");
    assert!(message.contains("@morrow/conflict"), "{message}");
    assert!(message.contains("@morrowlang/conflict"), "{message}");
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("@morrow/conflict"), "{manifest}");
    assert!(manifest.contains("@morrowlang/conflict"), "{manifest}");

    ok(&morrow(&home, &app, &["remove", "@morrow/conflict"]));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(!manifest.contains("@morrow/conflict"), "{manifest}");
    assert!(manifest.contains("@morrowlang/conflict"), "{manifest}");
    let _ = std::fs::remove_dir_all(&base);
}
