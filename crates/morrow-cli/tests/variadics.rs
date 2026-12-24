//! End-to-end tests for variadic parameters and explicit spread across the
//! interpreter, bytecode VM, standalone VM, fused executables and the native
//! refusal.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-variadics-{}-{label}-{index}",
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

const SOURCE: &str = r#"use std.text

fn sum(numbers: Number...) -> Number {
    var total: Number = 0
    for number in numbers {
        total += number
    }
    return total
}

fn legacyTotal(...numbers: Int) -> Int {
    var total: Int = 0
    for number in numbers {
        total += number
    }
    return total
}

fn labelled(prefix: Text, words: Text...) -> Text {
    let joined = std.text.join(words, "|")
    return "{prefix}:{joined}"
}

fn joinWith(separator: Text = ",", words: Text...) -> Text {
    return std.text.join(words, separator)
}

fn count(values: Int[]) -> Int {
    return values.len()
}

class Basket {
    base: Int
    fn total(extra: Int...) -> Int {
        var total: Int = self.base
        for value in extra {
            total += value
        }
        return total
    }
}

fn main() {
    let values = [1, 2, 3]
    print(sum())
    print(sum(1, 2, 3))
    print(sum(...values))
    print(sum(1, ...values, 4))
    print(legacyTotal(4, 5))
    print(labelled("items", "a", "b"))
    print(labelled("items", ...["x", "y"]))
    print(labelled(prefix: "named", ...["m", "n"]))
    print(joinWith())
    print(joinWith("-", "a", "b"))
    print(count(values))

    let basket = Basket(10)
    print(basket.total())
    print(basket.total(1, 2, 3))
    print(basket.total(...values))
    let empty: Int[] = []
    print(basket.total(...empty))
}
"#;

const EXPECTED: &str =
    "0\n6\n6\n11\n9\nitems:a|b\nitems:x|y\nnamed:m|n\n\na-b\n3\n10\n16\n16\n10\n";

#[test]
fn variadics_match_across_interpreter_vm_and_fused() {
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

    let image = directory.join("variadics.mbc");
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

    let fused = directory.join("variadics-fused");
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
fn native_backend_lowers_variadics() {
    for source in ["fn sum(values: Int...) -> Int { return 1 }\nfn main() { print(sum(1, 2)) }\n"] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("variadics-native");
        let build = morrow(
            &directory,
            &[
                "build",
                file.to_str().unwrap(),
                "-o",
                native.to_str().unwrap(),
            ],
        );
        assert!(build.status.success(), "{source}: {}", stderr(&build));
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
fn variadic_declaration_and_spread_errors() {
    for (source, code) in [
        (
            "fn bad(first: Int..., rest: Int) {}\nfn main() {}\n",
            "T092",
        ),
        (
            "fn bad(values: Int... = []) {}\nfn main() {}\n",
            "T092",
        ),
        (
            "fn sum(values: Int...) {}\nfn main() { let f = sum }\n",
            "T092",
        ),
        (
            "class Row(values: Int...)\nfn main() {}\n",
            "T092",
        ),
        (
            "class Box {\n    x: Int\n    constructor(x: Int...) {}\n}\nfn main() {}\n",
            "T092",
        ),
        (
            "fn take(value: Int) {}\nfn main() { take(...[1]) }\n",
            "T094",
        ),
        (
            "fn sum(values: Int...) -> Int { return values.len() }\nfn main() { print(sum([1, 2])) }\n",
            "T094",
        ),
        (
            "fn pair(first: Int, rest: Int...) {}\nfn main() { pair(...[1, 2]) }\n",
            "T094",
        ),
        (
            "fn sum(values: Int...) {}\nfn main() { sum(values: [1, 2]) }\n",
            "T094",
        ),
        (
            "fn sum(values: Int...) {}\nfn main() { sum(...[\"x\"]) }\n",
            "T030",
        ),
        (
            "fn sum(values: Int...) {}\nfn main() { sum(...1) }\n",
            "T030",
        ),
        (
            "fn label(prefix: Text, values: Text...) {}\nfn main() { label(\"x\", ...[ \"a\" ], prefix: \"y\") }\n",
            "T031",
        ),
        (
            "fn sum(values: Int...) {}\nfn main() { sum(label: ...[1]) }\n",
            "P0026",
        ),
        (
            "fn bad(values: Int..) {}\nfn main() {}\n",
            "P0012",
        ),
        (
            "fn bad(...values: Int...) {}\nfn main() {}\n",
            "P0012",
        ),
    ] {
        let (directory, file) = source_file("errors", source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()]);
        assert!(
            !output.status.success(),
            "{source}: expected {code}, but check passed"
        );
        assert!(
            stderr(&output).contains(&format!("error[{code}]")),
            "{source}: expected {code}, got:\n{}",
            stderr(&output)
        );
    }
}

#[test]
fn array_parameter_does_not_unpack_and_spread_needs_a_collection() {
    let (directory, file) = source_file(
        "extra-errors",
        "fn count(values: Int[]) -> Int { return values.len() }\nfn main() { print(count(1, 2, 3)) }\n",
    );
    let output = morrow(&directory, &["check", file.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("error[T031]"),
        "stderr: {}",
        stderr(&output)
    );

    let (directory, file) = source_file(
        "runtime-spread",
        "fn take(value: Int) {}\nfn main() { let values = [1, 2]; take(...values) }\n",
    );
    let output = morrow(&directory, &["run", file.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("error[T094]"),
        "stderr: {}",
        stderr(&output)
    );
}
