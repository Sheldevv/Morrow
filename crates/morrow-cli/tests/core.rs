//! End-to-end tests for the foundational `std.core` helpers on the built-in
//! `Option`, `Result` and `Range` types: interpreter, bytecode VM, standalone
//! VM, fused and native refusal, purity, diagnostics and runtime errors.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-core-{}-{label}-{index}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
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

fn source_file(label: &str, source: &str) -> (PathBuf, PathBuf) {
    let directory = temp_dir(label);
    let file = directory.join("main.morrow");
    std::fs::write(&file, source).unwrap();
    (directory, file)
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn run_direct(executable: &Path, cwd: &Path) -> Output {
    let home = cwd.join(".home");
    Command::new(executable)
        .current_dir(cwd)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .output()
        .unwrap_or_else(|error| panic!("{}: {error}", executable.display()))
}

const SOURCE: &str = r#"enum CoreError { Bad }

fn find(flag: Bool) -> Int? {
    if flag { return .Some(4) }
    return .None
}

fn parse(flag: Bool) -> Result<Int, CoreError> {
    if flag { return .Ok(10) }
    return .Err(CoreError.Bad)
}

fn doubled(value: Int?) -> Int? pure {
    return value.map(|item| item * 2)
}

fn bumped(value: Result<Int, CoreError>) -> Result<Int, CoreError> pure {
    return value.map(|item| item + 1)
}

fn main() {
    let found = find(true)
    print(found.map(|value| value + 1).unwrapOr(0))
    print(found.filter(|value| value > 3).unwrapOr(0))
    print(found.filter(|value| value > 10).isNone())
    print(found.andThen(|value| .Some(value * 2)).unwrapOr(0))
    print(found.andThen(|_value| .None).isNone())
    print(find(false).andThen(|value| { print("called"); .Some(value) }).isNone())
    let narrowed: Int? = found.andThen(|value| .Some(value + 5))
    print(narrowed.unwrapOr(0))
    print(doubled(found).unwrapOr(0))

    let ok = parse(true)
    print(ok.map(|value| value + 5).unwrapOr(0))
    print(ok.andThen(|value| .Ok(value * 2)).unwrapOr(0))
    print(ok.andThen(|_value| .Err(CoreError.Bad)).isErr())
    print(parse(false).map(|value| value + 5).isErr())
    print(parse(false).andThen(|value| { print("called"); .Ok(value) }).isErr())
    let narrowedResult: Result<Int, CoreError> = parse(true).andThen(|value| .Ok(value + 1))
    print(narrowedResult.unwrapOr(0))
    print(bumped(ok).unwrapOr(0))

    let range = 1..4
    print("{range.start()} {range.end()} {range.isInclusive()}")
    print(range.contains(1))
    print(range.contains(4))
    print((1..=4).contains(4))
    print((3..0).contains(2))
}
"#;

const EXPECTED: &str = "5\n4\ntrue\n8\ntrue\ntrue\n9\n8\n15\n20\ntrue\ntrue\ntrue\n11\n11\n1 4 false\ntrue\nfalse\ntrue\nfalse\n";

#[test]
fn core_helpers_match_across_interpreter_vm_and_fused() {
    let (directory, file) = source_file("models", SOURCE);
    let path = file.to_str().unwrap();

    let interpreter = morrow(&directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    assert_eq!(stdout(&interpreter), EXPECTED);

    let temporary_vm = morrow(&directory, &["run", "--bytecode", path]);
    assert!(
        temporary_vm.status.success(),
        "stderr: {}",
        stderr(&temporary_vm)
    );
    assert_eq!(stdout(&temporary_vm), EXPECTED);

    let image = directory.join("core.mbc");
    let build = morrow(
        &directory,
        &["build", "--bytecode", path, "-o", image.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let standalone = morrow(&directory, &["vm", image.to_str().unwrap()]);
    assert!(
        standalone.status.success(),
        "stderr: {}",
        stderr(&standalone)
    );
    assert_eq!(stdout(&standalone), EXPECTED);

    let fused = directory.join("core-fused");
    let build = morrow(
        &directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, &directory);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), EXPECTED);
}

#[test]
fn native_backend_lowers_core_helpers() {
    for source in [
        "enum CoreError { Bad }\nfn main() { let value: Result<Int, CoreError> = .Ok(2); print(value.map(|x| x + 1).unwrapOr(0)) }\n",
        "fn main() { let range = 0..3; print(range.start()) }\n",
    ] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("core-native");
        let build = morrow(
            &directory,
            &[
                "build",
                file.to_str().unwrap(),
                "-o",
                native.to_str().unwrap(),
            ],
        );
        assert!(
            build.status.success(),
            "{source}: {}",
            stderr(&build)
        );
        let interpreted = morrow(&directory, &["run", file.to_str().unwrap()]);
        assert!(
            interpreted.status.success(),
            "{source}: {}",
            stderr(&interpreted)
        );
        let run = std::process::Command::new(&native)
            .current_dir(&directory)
            .output()
            .expect("run native executable");
        assert!(
            run.status.success(),
            "{source}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&interpreted.stdout),
            "{source}"
        );
    }
}
#[test]
fn native_supported_option_helpers_match_the_interpreter() {
    let source = r#"fn main() {
    let value: Int? = .Some(2)
    print(value.map(|x| x + 1).unwrapOr(0))
    print(value.filter(|x| x > 1).unwrapOr(0))
    print(value.andThen(|x| .Some(x * 2)).unwrapOr(0))
    print(value.isSome())
    print(value.contains(2))
    let empty: Int? = .None
    print(empty.orElse(.Some(9)).unwrapOr(0))
}
"#;
    let (directory, file) = source_file("native-option-positive", source);
    let path = file.to_str().unwrap();
    let interpreter = morrow(&directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    let native = directory.join("core-native-ok");
    let build = morrow(&directory, &["build", path, "-o", native.to_str().unwrap()]);
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let executed = run_direct(&native, &directory);
    assert!(executed.status.success(), "stderr: {}", stderr(&executed));
    assert_eq!(stdout(&executed), stdout(&interpreter));
    assert_eq!(stdout(&executed), "3\n2\n4\ntrue\ntrue\n9\n");
}

#[test]
fn core_helpers_report_type_and_runtime_errors() {
    for (source, code) in [
        (
            "fn main() { let value: Int? = .Some(1); value.map() }\n",
            "T031",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.map(|x| x, 2) }\n",
            "T031",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.map(1) }\n",
            "T030",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.filter(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.map(|x, y| x) }\n",
            "T031",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.map(|x: Text| x) }\n",
            "T030",
        ),
        (
            "fn main() { let value: Int? = .Some(1); value.andThen(|x| x + 1) }\n",
            "T030",
        ),
        (
            "enum CoreError { Bad }\nfn main() { let value: Result<Int, CoreError> = .Ok(1); value.map(|x| x + 1, 2) }\n",
            "T031",
        ),
        (
            "enum CoreError { Bad }\nfn main() { let value: Result<Int, CoreError> = .Ok(1); value.andThen(|x| x + 1) }\n",
            "T030",
        ),
        (
            "enum CoreError { Bad }\nenum OtherError { Bad }\nfn make(x: Int) -> Result<Int, OtherError> { return .Ok(x) }\nfn main() { let value: Result<Int, CoreError> = .Ok(1); value.andThen(make) }\n",
            "T030",
        ),
        (
            "fn main() { let range = 0..3; range.start(1) }\n",
            "T031",
        ),
        (
            "fn main() { let range = 0..3; range.contains() }\n",
            "T031",
        ),
        (
            "fn main() { let range = 0..3; range.contains(\"x\") }\n",
            "T030",
        ),
    ] {
        let (directory, file) = source_file("type-errors", source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()]);
        assert!(!output.status.success(), "{source}: expected {code}");
        assert!(
            stderr(&output).contains(&format!("error[{code}]")),
            "{source}: {}",
            stderr(&output)
        );
    }

    let (directory, file) = source_file(
        "runtime-panic",
        "fn main() { let value: Int? = .Some(1); print(value.map(|x| { panic(\"map failed\"); x }).unwrapOr(0)) }\n",
    );
    let output = morrow(&directory, &["run", file.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(101), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("map failed"),
        "{}",
        stderr(&output)
    );
}
