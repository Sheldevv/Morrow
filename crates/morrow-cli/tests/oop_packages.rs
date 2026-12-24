//! End-to-end tests for configurable OOP modes, logical packages and imports.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_project(label: &str, mode: Option<&str>) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root =
        std::env::temp_dir().join(format!("morrow-oop-{}-{label}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    let language = mode
        .map(|mode| format!("\n[language]\noop_mode = \"{mode}\"\n"))
        .unwrap_or_default();
    write(
        &root.join("morrow.toml"),
        &format!(
            "[package]\nname = \"{label}\"\nversion = \"0.1.0\"\nkind = \"application\"\n{language}"
        ),
    );
    root
}

fn morrow(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(root)
        .env("MORROW_HOME", root.join(".morrow-home"))
        .env("HOME", root.join(".morrow-home"))
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .env_remove("MORROW_TOKEN")
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "command failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn project_mode_discovers_declarations_and_uses_packages() {
    let root = temp_project("project-mode", Some("project"));
    write(
        &root.join("src/entities/player.morrow"),
        "package game.entities\n\npub type Player = { pub health: Int }\n",
    );
    write(
        &root.join("src/game.morrow"),
        "package game\n\nfn main() {\n    let player = Player { health: 100 }\n    print(player.health)\n}\n",
    );
    ok(&morrow(&root, &["check", "src/game.morrow"]));
    assert_eq!(ok(&morrow(&root, &["run", "src/game.morrow"])), "100\n");
}

#[test]
fn file_mode_requires_explicit_imports_and_globs_stay_file_based() {
    let root = temp_project("file-mode", Some("file"));
    write(
        &root.join("src/entities/player.morrow"),
        "pub type Player = { pub health: Int }\n",
    );
    write(
        &root.join("src/entities/enemy.morrow"),
        "pub type Enemy = { pub damage: Int }\n",
    );
    write(
        &root.join("src/entities/deep/npc.morrow"),
        "pub type Npc = { pub name: Text }\n",
    );
    write(
        &root.join("src/main.morrow"),
        "import entities.{player, enemy}\n\nfn main() {\n    let p = Player { health: 10 }\n    let e = Enemy { damage: 2 }\n    print(p.health + e.damage)\n}\n",
    );
    ok(&morrow(&root, &["check", "src/main.morrow"]));
    assert_eq!(ok(&morrow(&root, &["run", "src/main.morrow"])), "12\n");

    // File glob imports direct child files only.
    write(
        &root.join("src/glob.morrow"),
        "import entities.*\n\nfn main() {\n    let p = Player { health: 3 }\n    print(p.health)\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/glob.morrow"])), "3\n");
    write(
        &root.join("src/nested.morrow"),
        "import entities.*\n\nfn main() {\n    let n = Npc { name: \"x\" }\n    print(n.name)\n}\n",
    );
    let nested = morrow(&root, &["check", "src/nested.morrow"]);
    assert!(!nested.status.success());
    assert!(stderr(&nested).contains("T010"), "{}", stderr(&nested));
    std::fs::remove_file(root.join("src/nested.morrow")).unwrap();

    // Without an import, a declaration in another file is not discovered.
    write(
        &root.join("src/nope.morrow"),
        "fn main() {\n    let p = Player { health: 1 }\n    print(p.health)\n}\n",
    );
    let nope = morrow(&root, &["check", "src/nope.morrow"]);
    assert!(!nope.status.success());
    assert!(stderr(&nope).contains("T010"), "{}", stderr(&nope));
    std::fs::remove_file(root.join("src/nope.morrow")).unwrap();

    // A namespace alias exposes only qualified names.
    write(
        &root.join("src/alias.morrow"),
        "import entities.player as p\n\nfn main() {\n    let x = p.Player { health: 7 }\n    print(x.health)\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/alias.morrow"])), "7\n");
    write(
        &root.join("src/alias_only.morrow"),
        "import entities.player as p\n\nfn main() {\n    let x = Player { health: 7 }\n    print(x.health)\n}\n",
    );
    let alias_only = morrow(&root, &["check", "src/alias_only.morrow"]);
    assert!(!alias_only.status.success());
    assert!(
        stderr(&alias_only).contains("T010"),
        "{}",
        stderr(&alias_only)
    );
    std::fs::remove_file(root.join("src/alias_only.morrow")).unwrap();
}

#[test]
fn hybrid_default_supports_packages_aliases_selection_groups_and_globs() {
    let root = temp_project("hybrid-mode", None);
    write(
        &root.join("src/entities/player.morrow"),
        "package game.entities\n\npub type Player = { pub health: Int }\npub fn playerName() -> Text = \"p\"\n",
    );
    write(
        &root.join("src/entities/enemy.morrow"),
        "package game.entities\n\npub type Enemy = { pub damage: Int }\n",
    );
    write(
        &root.join("src/systems/combat.morrow"),
        "package game.systems\n\npub fn fight() -> Int = 9\n",
    );
    write(
        &root.join("src/main.morrow"),
        "package game\n\nimport game.entities as entities\nimport game.systems.fight\n\nfn main() {\n    let p = entities.Player { health: 4 }\n    let e = Enemy { damage: 2 }\n    print(p.health + e.damage)\n    print(fight())\n    print(entities.playerName())\n}\n",
    );
    ok(&morrow(&root, &["check", "src/main.morrow"]));
    assert_eq!(ok(&morrow(&root, &["run", "src/main.morrow"])), "6\n9\np\n");

    // Grouped imports with per-item aliases and a group wildcard.
    write(
        &root.join("src/group.morrow"),
        "package other\n\nimport game.{entities as ent, systems as sys}\n\nfn main() {\n    let p = ent.Player { health: 5 }\n    print(p.health)\n    print(sys.fight())\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/group.morrow"])), "5\n9\n");
    write(
        &root.join("src/group_glob.morrow"),
        "package other\n\nimport game.{entities, systems}.*\n\nfn main() {\n    let p = Player { health: 5 }\n    print(p.health)\n    print(fight())\n}\n",
    );
    assert_eq!(
        ok(&morrow(&root, &["run", "src/group_glob.morrow"])),
        "5\n9\n"
    );
    write(
        &root.join("src/selected.morrow"),
        "package other\n\nimport game.entities.{Player, Enemy}\n\nfn main() {\n    let p = Player { health: 1 }\n    let e = Enemy { damage: 2 }\n    print(p.health + e.damage)\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/selected.morrow"])), "3\n");
}

#[test]
fn visibility_ambiguity_and_explicit_import_precedence() {
    let root = temp_project("visibility", Some("hybrid"));
    write(
        &root.join("src/a.morrow"),
        "package pkg.a\n\npub fn open() -> Int = 1\npub fn value() -> Int = 1\npub(package) fn semi() -> Int = 10\n",
    );
    write(
        &root.join("src/b.morrow"),
        "package pkg.b\n\npub fn value() -> Int = 2\n",
    );
    write(
        &root.join("src/hidden.morrow"),
        "package pkg.b\n\nimport pkg.a.semi\n\nfn main() {\n    print(semi())\n}\n",
    );
    let hidden = morrow(&root, &["check", "src/hidden.morrow"]);
    assert!(!hidden.status.success());
    assert!(stderr(&hidden).contains("T012"), "{}", stderr(&hidden));
    write(&root.join("src/hidden.morrow"), "package pkg.b\n");

    // A sibling file in the same package can use `pub(package)`.
    write(
        &root.join("src/a_sibling.morrow"),
        "package pkg.a\n\nfn main() {\n    print(semi())\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/a_sibling.morrow"])), "10\n");

    // Two packages expose the same name: unqualified use is ambiguous.
    write(
        &root.join("src/ambiguous.morrow"),
        "package app\n\nfn main() {\n    print(value())\n}\n",
    );
    let ambiguous = morrow(&root, &["check", "src/ambiguous.morrow"]);
    assert!(!ambiguous.status.success());
    assert!(
        stderr(&ambiguous).contains("T013"),
        "{}",
        stderr(&ambiguous)
    );
    std::fs::remove_file(root.join("src/ambiguous.morrow")).unwrap();

    // Qualification resolves the ambiguity.
    write(
        &root.join("src/qualified.morrow"),
        "package app\n\nfn main() {\n    print(pkg.a.value())\n    print(pkg.b.value())\n}\n",
    );
    assert_eq!(
        ok(&morrow(&root, &["run", "src/qualified.morrow"])),
        "1\n2\n"
    );

    // An explicit import wins over project-wide discovery.
    write(
        &root.join("src/explicit.morrow"),
        "package app\n\nimport pkg.a.value\n\nfn main() {\n    print(value())\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/explicit.morrow"])), "1\n");
}

#[test]
fn circular_dependencies_follow_package_rules() {
    let root = temp_project("cycle", Some("hybrid"));
    write(
        &root.join("src/a.morrow"),
        "package pkg.a\n\nimport pkg.b.*\npub fn a() -> Int = b()\n",
    );
    write(
        &root.join("src/b.morrow"),
        "package pkg.b\n\nimport pkg.a.*\npub fn b() -> Int = a()\n",
    );
    write(
        &root.join("src/main.morrow"),
        "package app\n\nimport pkg.a.a\n\nfn main() {\n    print(a())\n}\n",
    );
    let cycle = morrow(&root, &["check", "src/main.morrow"]);
    assert!(!cycle.status.success());
    let text = stderr(&cycle);
    assert!(text.contains("M-1"), "{text}");
    assert!(text.contains("pkg.a -> pkg.b -> pkg.a"), "{text}");
    std::fs::remove_file(root.join("src/a.morrow")).unwrap();
    std::fs::remove_file(root.join("src/b.morrow")).unwrap();
    std::fs::remove_file(root.join("src/main.morrow")).unwrap();

    // Cycles within one package remain legal.
    write(
        &root.join("src/same_a.morrow"),
        "package same\n\npub fn sameA() -> Int = sameB() + 1\n",
    );
    write(
        &root.join("src/same_b.morrow"),
        "package same\n\npub fn sameB() -> Int = sameA() + 1\n",
    );
    write(
        &root.join("src/same_main.morrow"),
        "package same\n\nfn main() {\n    print(1)\n}\n",
    );
    ok(&morrow(&root, &["check", "src/same_main.morrow"]));

    // File-oriented mode has no package cycle error: file imports may cycle.
    let file_root = temp_project("file-cycle", Some("file"));
    write(
        &file_root.join("src/a.morrow"),
        "import b.*\npub fn a() -> Int = b()\n",
    );
    write(
        &file_root.join("src/b.morrow"),
        "import a.*\npub fn b() -> Int = a()\n",
    );
    write(
        &file_root.join("src/main.morrow"),
        "import a.a\n\nfn main() {\n    print(a())\n}\n",
    );
    ok(&morrow(&file_root, &["check", "src/main.morrow"]));
}

#[test]
fn file_mode_rejects_packages_and_invalid_mode_is_reported() {
    let root = temp_project("file-package", Some("file"));
    write(
        &root.join("src/main.morrow"),
        "package game\n\nfn main() { print(1) }\n",
    );
    let error = morrow(&root, &["check", "src/main.morrow"]);
    assert!(!error.status.success());
    assert!(stderr(&error).contains("T014"), "{}", stderr(&error));

    let invalid = temp_project("invalid-mode", Some("weird"));
    write(&invalid.join("src/main.morrow"), "fn main() { print(1) }\n");
    let output = morrow(&invalid, &["check", "src/main.morrow"]);
    assert_eq!(output.status.code(), Some(2));
    let text = stderr(&output);
    assert!(
        text.contains("project") && text.contains("file") && text.contains("hybrid"),
        "{text}"
    );
}

#[test]
fn check_picks_up_changes_in_imported_files() {
    let root = temp_project("incremental", Some("file"));
    write(&root.join("src/lib.morrow"), "pub fn answer() -> Int = 1\n");
    write(
        &root.join("src/main.morrow"),
        "import lib.answer\n\nfn main() {\n    print(answer())\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/main.morrow"])), "1\n");
    write(&root.join("src/lib.morrow"), "pub fn answer() -> Int = 2\n");
    assert_eq!(ok(&morrow(&root, &["run", "src/main.morrow"])), "2\n");
    ok(&morrow(&root, &["check", "src/main.morrow"]));
}

#[test]
fn build_supports_multifile_projects_in_every_mode() {
    for mode in ["project", "file", "hybrid"] {
        let root = temp_project(&format!("build-{mode}"), Some(mode));
        let (entity_header, main_imports) = match mode {
            "project" => ("package game.entities\n\n", "package game\n\n"),
            "file" => ("", "import entities.{player}\n\n"),
            _ => (
                "package game.entities\n\n",
                "package game\n\nimport game.entities.{Player, OFFSET, bonus}\n\n",
            ),
        };
        write(
            &root.join("src/entities/player.morrow"),
            &format!(
                "{entity_header}pub type Player = {{ pub health: Int }}\npub const OFFSET: Int = 2\npub fn bonus() -> Int = 5\n"
            ),
        );
        write(
            &root.join("src/main.morrow"),
            &format!(
                "{main_imports}fn main() {{\n    let p = Player {{ health: 4 }}\n    print(p.health + bonus() + OFFSET)\n}}\n"
            ),
        );

        // Bytecode uses the default `src/main.morrow` entry when no file is given.
        let bytecode = root.join("main.mbc");
        ok(&morrow(
            &root,
            &["build", "--bytecode", "-o", bytecode.to_str().unwrap()],
        ));
        assert_eq!(
            ok(&morrow(&root, &["vm", bytecode.to_str().unwrap()])),
            "11\n"
        );

        let fused = root.join("fused");
        ok(&morrow(
            &root,
            &[
                "build",
                "--fused",
                "src/main.morrow",
                "-o",
                fused.to_str().unwrap(),
            ],
        ));
        let fused_output = Command::new(&fused).output().unwrap();
        assert_eq!(ok(&fused_output), "11\n");

        let native = root.join("native");
        ok(&morrow(
            &root,
            &["build", "src/main.morrow", "-o", native.to_str().unwrap()],
        ));
        let native_output = Command::new(&native).output().unwrap();
        assert_eq!(ok(&native_output), "11\n");
    }
}

#[test]
fn bytecode_and_fused_builds_include_package_functions_and_namespace_aliases() {
    let root = temp_project("build-package-alias", Some("hybrid"));
    write(
        &root.join("src/entities/player.morrow"),
        "package game.entities\n\npub fn bonus() -> Int = 5\n",
    );
    write(
        &root.join("src/main.morrow"),
        "package game\n\nimport game.entities as entities\n\nfn main() {\n    print(entities.bonus())\n}\n",
    );
    assert_eq!(ok(&morrow(&root, &["run", "src/main.morrow"])), "5\n");

    let bytecode = root.join("alias.mbc");
    ok(&morrow(
        &root,
        &[
            "build",
            "--bytecode",
            "src/main.morrow",
            "-o",
            bytecode.to_str().unwrap(),
        ],
    ));
    assert_eq!(
        ok(&morrow(&root, &["vm", bytecode.to_str().unwrap()])),
        "5\n"
    );

    let fused = root.join("alias-fused");
    ok(&morrow(
        &root,
        &[
            "build",
            "--fused",
            "src/main.morrow",
            "-o",
            fused.to_str().unwrap(),
        ],
    ));
    let fused_output = Command::new(&fused).output().unwrap();
    assert_eq!(ok(&fused_output), "5\n");
}

#[test]
fn package_declaration_must_come_first_and_once() {
    let root = temp_project("package-syntax", Some("hybrid"));
    write(
        &root.join("src/late.morrow"),
        "fn helper() -> Int = 1\npackage game\nfn main() { print(1) }\n",
    );
    let late = morrow(&root, &["check", "src/late.morrow"]);
    assert!(!late.status.success());
    assert!(stderr(&late).contains("P0017"), "{}", stderr(&late));

    write(
        &root.join("src/twice.morrow"),
        "package a\npackage b\nfn main() { print(1) }\n",
    );
    let twice = morrow(&root, &["check", "src/twice.morrow"]);
    assert!(!twice.status.success());
    assert!(stderr(&twice).contains("P0017"), "{}", stderr(&twice));
}
