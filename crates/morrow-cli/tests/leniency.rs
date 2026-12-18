//! End-to-end tests for the configurable leniency profiles, attributes,
//! project `[syntax]` configuration, runtime conversions and isolation.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-leniency-{}-{label}-{index}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn morrow(cwd: &Path, args: &[&str]) -> Output {
    let home = cwd.join(".home");
    std::fs::create_dir_all(&home).unwrap();
    Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn check_source(label: &str, source: &str) -> Output {
    let directory = temp_dir(label);
    let file = directory.join("main.morrow");
    write(&file, source);
    morrow(&directory, &["check", file.to_str().unwrap()])
}

fn run_source(label: &str, source: &str) -> Output {
    let directory = temp_dir(label);
    let file = directory.join("main.morrow");
    write(&file, source);
    morrow(&directory, &["run", file.to_str().unwrap()])
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "morrow failed:\nstdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

fn assert_error(output: &Output, needle: &str) {
    assert!(
        !output.status.success(),
        "expected failure, got stdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
    let combined = format!("{}{}", stdout(output), stderr(output));
    assert!(
        combined.contains(needle),
        "expected `{needle}` in output:\n{combined}"
    );
}

#[test]
fn strict_is_the_default_and_keeps_all_implicit_conversions_off() {
    for source in [
        "fn main() { let x: Float = 1 }",
        "fn main() { print(1 + 2.0) }",
        "fn main() { print(1.0 == 1) }",
        "fn main() { let s: Text = 'a' }",
        "fn main() { let o: Option<Int> = 1 }",
        "fn main() { let j: Json = 1 }",
    ] {
        let output = check_source("strict", source);
        assert_error(&output, "error[T030]");
    }
}

#[test]
fn slight_allows_numeric_widening_but_keeps_integer_division_integer() {
    let source = r#"
@leniency("slight")
fn main() {
    let score: Int = 5
    let max: Int = 2
    let ratio: Float = score / max
    print(ratio)
    let mixed: Float = 1 + 2.5
    print(mixed)
    print(1.0 == 1)
}
"#;
    let output = run_source("slight", source);
    assert_eq!(assert_ok(&output), "2.0\n3.5\ntrue\n");

    for source in [
        "@leniency(\"slight\")\nfn main() { let s: Text = 'a' }",
        "@leniency(\"slight\")\nfn main() { let j: Json = 1 }",
        "@leniency(\"slight\")\nfn main() { let n: Int = 1.0 }",
    ] {
        let output = check_source("slight-no", source);
        assert_error(&output, "error[T030]");
    }

    // Slight wraps values into an Option where an Option is expected.
    let wrapped = run_source(
        "slight-option",
        "@leniency(\"slight\")\nfn main() { let o: Option<Int> = 1\nprint(o.unwrapOr(0)) }",
    );
    assert_eq!(assert_ok(&wrapped), "1\n");
}

#[test]
fn lenient_adds_char_text_and_option_wrapping_but_not_narrowing_or_dynamic() {
    let source = r#"
@leniency("lenient")
fn main() {
    let s: Text = 'a'
    print(s)
    let o: Option<Int> = 3
    print(o.unwrapOr(0))
}
"#;
    let output = run_source("lenient", source);
    assert_eq!(assert_ok(&output), "a\n3\n");

    for source in [
        "@leniency(\"lenient\")\nfn main() { let n: Int = 1.0 }",
        "@leniency(\"lenient\")\nfn main() { let j: Json = 1 }",
        "@leniency(\"lenient\")\nfn main() { let x = .Some(1)\nlet y: Int = x }",
    ] {
        let output = check_source("lenient-no", source);
        assert_error(&output, "error[T030]");
    }
}

#[test]
fn dynamic_resolves_json_values_at_runtime_and_reports_type_failures() {
    let source = r#"
@leniency("dynamic")
fn main() {
    let as_json: Json = 41
    let as_int: Int = as_json
    print(as_int + 1)
    let text: Json = "hi"
    let as_text: Text = text
    print(as_text)
    let flag: Json = true
    let as_bool: Bool = flag
    print(as_bool)
}
"#;
    let output = run_source("dynamic", source);
    assert_eq!(assert_ok(&output), "42\nhi\ntrue\n");

    let bad = run_source(
        "dynamic-bad",
        "@leniency(\"dynamic\")\nfn main() {\n    let text: Json = \"hi\"\n    let n: Int = text\n    print(n)\n}\n",
    );
    assert_error(&bad, "dynamic conversion failed");
    assert_eq!(bad.status.code(), Some(101));

    let check = check_source(
        "dynamic-strict",
        "fn main() {\n    let j: Json = 1\n    let n: Int = j\n}\n",
    );
    assert_error(&check, "error[T030]");
}

#[test]
fn fault_tolerant_isolates_declared_errors_and_never_catches_panics() {
    let source = r#"
enum AppError { Bad(message: Text) }
fn fail() throws AppError { throw AppError.Bad("boom") }
@leniency("fault-tolerant")
fn main() {
    let recovered = isolate(|| fail())
    match recovered {
        .Ok(value) => print(value)
        .Err(error) => print("recovered: {error}")
    }
    let widened: Float = 1
    print(widened)
}
"#;
    let output = run_source("fault", source);
    assert_eq!(assert_ok(&output), "recovered: Bad(boom)\n1.0\n");

    let panic = run_source(
        "fault-panic",
        r#"
enum AppError { Bad }
fn maybe(flag: Bool) throws AppError {
    if flag { throw AppError.Bad }
    panic("unrecoverable")
}
@leniency("fault-tolerant")
fn main() {
    let result = isolate(|| maybe(false))
    print("not reached")
}
"#,
    );
    assert_error(&panic, "panic: unrecoverable");
    assert_eq!(panic.status.code(), Some(101));
    assert!(!stdout(&panic).contains("not reached"));

    let explicit = check_source(
        "fault-explicit",
        r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
fn main() {
    let r = isolate(|| fail())
}
"#,
    );
    assert_error(&explicit, "error[E023]");
}

#[test]
fn attributes_apply_to_files_functions_oop_items_blocks_and_statements() {
    let source = r#"
@file:leniency("slight")

@leniency("lenient")
type Boxed = { ratio: Float = 1 }

type Holder = { value: Int }

@leniency("slight")
const RATIO: Float = 1

@leniency("slight")
extend Holder {
    fn asFloat(self: view Holder) -> Float { return self.value }
}

fn fromFile() -> Float {
    return 2
}

fn main() {
    let boxed: Boxed = Boxed {}
    print(boxed.ratio)
    let holder = Holder { value: 7 }
    print(holder.asFloat())
    print(fromFile())
    print(RATIO)
    @leniency("slight")
    let single: Float = 1
    print(single)
    @leniency("lenient") {
        let ch: Text = 'z'
        print(ch)
    }
    print(1 + 2.0)
}
"#;
    let output = run_source("targets", source);
    assert_eq!(assert_ok(&output), "1.0\n7.0\n2.0\n1.0\n1.0\nz\n3.0\n");

    // Leaving a block restores the enclosing strict profile.
    let restored = check_source(
        "restore-block",
        r#"
fn main() {
    @leniency("lenient") {
        let ok: Text = 'x'
    }
    let bad: Text = 'x'
}
"#,
    );
    assert_error(&restored, "error[T030]");
    assert!(stderr(&restored).contains(":6:"), "{}", stderr(&restored));

    // A statement attribute applies only to that statement.
    let stmt = check_source(
        "restore-stmt",
        r#"
fn main() {
    @leniency("slight")
    let first: Float = 1
    let second: Float = 1
}
"#,
    );
    assert_error(&stmt, "error[T030]");
    assert!(stderr(&stmt).contains(":5:"), "{}", stderr(&stmt));

    // A nested strict block overrides the enclosing lenient profile.
    let nested = check_source(
        "nested-strict",
        r#"
@leniency("lenient")
fn main() {
    let ok: Text = 'a'
    @leniency("strict") {
        let bad: Text = 'b'
    }
}
"#,
    );
    assert_error(&nested, "error[T030]");

    // A function attribute overrides the file profile for that function only.
    let function = run_source(
        "function-override",
        r#"
@file:leniency("strict")
@leniency("slight")
fn main() {
    let x: Float = 1
    print(x)
}
"#,
    );
    assert_eq!(assert_ok(&function), "1.0\n");

    // A dynamic declaration attribute followed by a scoped override.
    let dynamic = run_source(
        "declaration-override",
        r#"
@leniency("dynamic")
enum Mode { A, B }
fn main() {
    @leniency("strict")
    let x: Int = 1
    print(x)
}
"#,
    );
    assert_eq!(assert_ok(&dynamic), "1\n");
}

#[test]
fn rules_can_be_overridden_independently_of_a_profile() {
    let dynamic_off = check_source(
        "rule-off",
        r#"
@file:leniency("dynamic")
@file:dynamic_values(false)
fn main() { let j: Json = 1 }
"#,
    );
    assert_error(&dynamic_off, "error[T030]");

    let casts_on = run_source(
        "rule-on",
        r#"
@leniency("strict")
@implicit_casts(true)
fn main() {
    let x: Float = 1
    print(x)
}
"#,
    );
    assert_eq!(assert_ok(&casts_on), "1.0\n");

    let isolation_on = run_source(
        "isolation-on",
        r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
@leniency("strict")
@recoverable_errors("isolated")
fn main() {
    let r = isolate(|| fail())
    print(r.isErr())
}
"#,
    );
    assert_eq!(assert_ok(&isolation_on), "true\n");

    // A profile resets earlier rule overrides, including isolation.
    let reset = check_source(
        "profile-reset",
        r#"
enum AppError { Bad }
fn fail() throws AppError { throw AppError.Bad }
@recoverable_errors("isolated")
@leniency("strict")
fn main() {
    let r = isolate(|| fail())
}
"#,
    );
    assert_error(&reset, "error[E023]");
}

#[test]
fn project_syntax_configuration_sets_base_defaults_and_rules() {
    let directory = temp_dir("project-config");
    write(
        &directory.join("morrow.toml"),
        "[package]\nname = \"lenproj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"slight\"\n",
    );
    write(
        &directory.join("src/main.morrow"),
        "fn main() {\n    let x: Float = 3\n    print(x)\n}\n",
    );
    let output = morrow(&directory, &["run"]);
    assert_eq!(assert_ok(&output), "3.0\n");

    // An explicit rule turns the configured profile's casts off.
    write(
        &directory.join("morrow.toml"),
        "[package]\nname = \"lenproj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"slight\"\n\n[syntax.rules]\nimplicit_casts = false\n",
    );
    let output = morrow(&directory, &["check"]);
    assert_error(&output, "error[T030]");

    // Dynamic values can be enabled independently under strict.
    write(
        &directory.join("morrow.toml"),
        "[package]\nname = \"lenproj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"strict\"\n\n[syntax.rules]\ndynamic_values = true\n",
    );
    write(
        &directory.join("src/main.morrow"),
        "fn main() {\n    let j: Json = 9\n    let n: Int = j\n    print(n)\n}\n",
    );
    let output = morrow(&directory, &["run"]);
    assert_eq!(assert_ok(&output), "9\n");

    // Isolation is available at strict through the independent rule.
    write(
        &directory.join("morrow.toml"),
        "[package]\nname = \"lenproj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"strict\"\n\n[syntax.rules]\nrecoverable_errors = \"isolated\"\n",
    );
    write(
        &directory.join("src/main.morrow"),
        "enum AppError { Bad }\nfn fail() throws AppError { throw AppError.Bad }\nfn main() {\n    let r = isolate(|| fail())\n    print(r.isErr())\n}\n",
    );
    let output = morrow(&directory, &["run"]);
    assert_eq!(assert_ok(&output), "true\n");

    // Unknown settings are rejected at manifest load.
    write(
        &directory.join("morrow.toml"),
        "[package]\nname = \"lenproj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"extreme\"\n",
    );
    let output = morrow(&directory, &["check"]);
    assert_error(&output, "unknown leniency profile");
}

#[test]
fn invalid_and_misplaced_leniency_attributes_are_diagnosed() {
    for (source, needle) in [
        ("@leniency(\"extreme\")\nfn main() {}\n", "error[T095]"),
        ("@leniency()\nfn main() {}\n", "error[T095]"),
        ("@implicit_casts(\"yes\")\nfn main() {}\n", "error[T095]"),
        (
            "@recoverable_errors(\"off\")\nfn main() {}\n",
            "error[T095]",
        ),
        ("fn main() {}\n@file:leniency(\"slight\")\n", "error[P0016]"),
        (
            "fn helper() {}\n@file:leniency(\"slight\")\nfn main() {}\n",
            "error[P0016]",
        ),
    ] {
        let output = check_source("invalid-attr", source);
        assert_error(&output, needle);
    }
}

#[test]
fn interpreter_vm_fused_and_tests_agree_for_lenient_programs() {
    let directory = temp_dir("engines");
    let source = r#"
@leniency("slight")
@test
fn conversionWorks() {
    let score: Int = 5
    let max: Int = 2
    let ratio: Float = score / max
    assert(ratio == 2.0, "integer division runs first")
    let mixed: Float = 1 + 2.5
    assert(mixed == 3.5, "mixed arithmetic widens")
}

@leniency("slight")
fn main() {
    let ratio: Float = 5 / 2
    print(ratio)
    print(1 + 2.5)
}
"#;
    let file = directory.join("main.morrow");
    write(&file, source);

    let interpreted = morrow(&directory, &["run", file.to_str().unwrap()]);
    let expected = assert_ok(&interpreted);
    assert_eq!(expected, "2.0\n3.5\n");

    let bytecode = directory.join("main.mbc");
    let build = morrow(
        &directory,
        &[
            "build",
            "--bytecode",
            file.to_str().unwrap(),
            "-o",
            bytecode.to_str().unwrap(),
        ],
    );
    assert_ok(&build);
    let vm = morrow(&directory, &["vm", bytecode.to_str().unwrap()]);
    assert_eq!(assert_ok(&vm), expected);

    let fused = directory.join("app");
    let build = morrow(
        &directory,
        &[
            "build",
            "--fused",
            file.to_str().unwrap(),
            "-o",
            fused.to_str().unwrap(),
        ],
    );
    assert_ok(&build);
    let fused_run = Command::new(&fused).output().unwrap();
    assert_eq!(assert_ok(&fused_run), expected);

    let tests = morrow(&directory, &["test", file.to_str().unwrap()]);
    assert_ok(&tests);
    assert!(stdout(&tests).contains("test conversionWorks ... ok"));

    // The native direct backend compiles the lenient conversions too.
    let native = directory.join("native-app");
    let build = morrow(
        &directory,
        &[
            "build",
            file.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert_ok(&build);
    let native_run = Command::new(&native).output().unwrap();
    assert_eq!(assert_ok(&native_run), expected);
}

#[test]
fn leniency_never_disables_safety_or_failure_reporting() {
    // Integer division by zero stays an integer error even when widened later.
    let div = run_source(
        "div-zero",
        "@leniency(\"slight\")\nfn main() {\n    let z: Float = 1 / 0\n    print(z)\n}\n",
    );
    assert_error(&div, "integer division by zero");
    assert_eq!(div.status.code(), Some(101));

    // Checked overflow is unchanged by implicit widening.
    let overflow = run_source(
        "overflow",
        "@leniency(\"slight\")\nfn main() {\n    let z: Float = 9223372036854775807 + 1\n    print(z)\n}\n",
    );
    assert_error(&overflow, "integer overflow");
    assert_eq!(overflow.status.code(), Some(101));

    // Bounds checks are unchanged in dynamic mode.
    let bounds = run_source(
        "bounds",
        "@leniency(\"dynamic\")\nfn main() {\n    let xs = [1, 2]\n    print(xs[5])\n}\n",
    );
    assert_error(&bounds, "out of bounds");
    assert_eq!(bounds.status.code(), Some(101));

    // Narrowing stays explicit in every leniency profile.
    for profile in ["slight", "lenient", "dynamic", "fault-tolerant"] {
        let output = check_source(
            "narrow",
            &format!("@leniency(\"{profile}\")\nfn main() {{\n    let n: Int = 1.9\n}}\n"),
        );
        assert_error(&output, "error[T030]");
    }
}
