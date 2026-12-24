//! End-to-end tests for the foundational `std.text` functions: interpreter,
//! bytecode VM, standalone VM, fused and native refusal, purity, diagnostics
//! and runtime errors.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-text-{}-{label}-{index}",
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

fn shout(text: Text) -> Text pure {
    return std.text.toUpper(std.text.trim(text))
}

fn decodeOrEmpty(bytes: Int[]) -> Text pure {
    return std.text.decodeUtf8(bytes) catch (_error) { "" }
}

fn decodeStrict(bytes: Int[]) -> Text throws ParseError pure {
    return std.text.decodeUtf8(bytes)?
}

fn main() {
    print(std.text.trim("  hi  "))
    print(std.text.toLower("MiXeD"))
    print(std.text.toUpper("MiXeD"))
    print(std.text.split("a,b,c", ","))
    print(std.text.splitWhitespace("  one\t two\nthree "))
    print(std.text.join(["a", "b", "c"], "-"))
    let items = ["x", "y"]
    print(std.text.join(items, ":"))
    print(std.text.contains("hello world", "lo w"))
    print(std.text.startsWith("hello", "he"))
    print(std.text.endsWith("hello", "lo"))
    print(std.text.replace("banana", "na", "NA"))
    print(std.text.chars("aé"))
    print(std.text.lines("a\nb\n"))
    print(std.text.bytes("Aé"))
    print(std.text.repeat("ab", 3))
    let empty = std.text.repeat("x", 0)
    print("[{empty}]")
    print(shout("  ok  "))

    let encoded = std.text.encodeUtf8("Aé")
    print(encoded)
    print(std.text.bytes("Aé") == encoded)
    print(std.text.encodeUtf8("").len())
    print(std.text.decodeUtf8(encoded).unwrapOr("?"))
    let raw: Int[3] = [65, 195, 169]
    print(std.text.decodeUtf8(raw).unwrapOr("?"))
    print(std.text.decodeUtf8([240, 159, 152, 128]).unwrapOr("?"))
    let decodedEmpty = std.text.decodeUtf8([]) catch (_error) { "?" }
    print("[{decodedEmpty}]")
    print(std.text.decodeUtf8([255]).isErr())
    print(std.text.decodeUtf8([195]).isErr())
    print(std.text.decodeUtf8([192, 128]).isErr())
    print(std.text.decodeUtf8([237, 160, 128]).isErr())
    print(std.text.decodeUtf8([244, 144, 128, 128]).isErr())
    print(std.text.decodeUtf8([128]).isErr())
    print(std.text.decodeUtf8([256]).isErr())
    print(std.text.decodeUtf8([-1]).isErr())
    match std.text.decodeUtf8([255]) {
        .Ok(text) => print(text)
        .Err(ParseError.Invalid(message)) => print(message)
    }
    match std.text.decodeUtf8([256]) {
        .Ok(text) => print(text)
        .Err(ParseError.Invalid(message)) => print(message)
    }
    print(decodeOrEmpty(encoded))
    print(decodeOrEmpty([255]))
    print(decodeStrict([65, 66]) catch (_error) { "?" })
    print(decodeStrict([255]) catch (_error) { "?" })
}
"#;

const EXPECTED: &str = "hi\nmixed\nMIXED\n[a, b, c]\n[one, two, three]\na-b-c\nx:y\ntrue\ntrue\ntrue\nbaNANA\n[a, é]\n[a, b]\n[65, 195, 169]\nababab\n[]\nOK\n[65, 195, 169]\ntrue\n0\nAé\nAé\n😀\n[]\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ninvalid UTF-8 at byte 0\nbyte value out of range at index 0\nAé\n\nAB\n?\n";

#[test]
fn text_functions_match_across_interpreter_vm_and_fused() {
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

    let image = directory.join("text.mbc");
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

    let fused = directory.join("text-fused");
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
fn native_backend_lowers_std_text() {
    for source in [
        "fn main() { print(std.text.trim(\"  x  \")) }\n",
        "fn main() { print(std.text.encodeUtf8(\"x\")) }\n",
        "fn main() { print(std.text.decodeUtf8([65])) }\n",
    ] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("text-native");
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
fn text_reports_type_arity_and_runtime_errors() {
    for (source, code) in [
        ("fn main() { print(std.text.trim(1)) }\n", "T030"),
        ("fn main() { print(std.text.trim()) }\n", "T031"),
        (
            "fn main() { print(std.text.contains(\"a\", \"b\", \"c\")) }\n",
            "T031",
        ),
        (
            "fn main() { print(std.text.repeat(\"a\", \"2\")) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.join([1, 2], \",\")) }\n",
            "T030",
        ),
        ("fn main() { print(std.text.encodeUtf8(1)) }\n", "T030"),
        ("fn main() { print(std.text.encodeUtf8()) }\n", "T031"),
        (
            "fn main() { print(std.text.decodeUtf8(\"abc\")) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.decodeUtf8([\"a\"])) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.decodeUtf8([65], [66])) }\n",
            "T031",
        ),
        (
            "fn main() { let text = std.text.decodeUtf8([65])? }\n",
            "E022",
        ),
        ("fn main() { print(std.text.nope(\"a\")) }\n", "T011"),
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

    for (source, message) in [
        (
            "fn main() { print(std.text.repeat(\"a\", -1)) }\n",
            "non-negative",
        ),
        (
            "fn main() { print(std.text.repeat(\"a\", 9223372036854775807)) }\n",
            "too large",
        ),
    ] {
        let (directory, file) = source_file("runtime-errors", source);
        let output = morrow(&directory, &["run", file.to_str().unwrap()]);
        assert_eq!(
            output.status.code(),
            Some(101),
            "{source}: {}",
            stderr(&output)
        );
        assert!(
            stderr(&output).contains(message),
            "{source}: {}",
            stderr(&output)
        );
    }
}
