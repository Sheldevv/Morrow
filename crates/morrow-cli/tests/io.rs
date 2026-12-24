//! End-to-end tests for `std.io`: standard input, output helpers, stream
//! capabilities, VM/fused parity, purity and the native refusal.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory =
        std::env::temp_dir().join(format!("morrow-io-{}-{label}-{index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn morrow(cwd: &Path, args: &[&str], stdin: &str) -> Output {
    let home = cwd.join(".home");
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"));
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(stdin.as_bytes());
    }
    child.wait_with_output().unwrap()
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

const GREETING: &str = "use std.io\n\nfn main() {\n    let name: Text = input(\"What's your name? \")\n    print(\"Hello, {name}!\")\n}\n";

#[test]
fn run_reads_stdin_with_python_style_input() {
    let (directory, file) = source_file("run", GREETING);
    let output = morrow(&directory, &["run", file.to_str().unwrap()], "Ada\r\n");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "What's your name? Hello, Ada!\n");
    assert_eq!(stderr(&output), "");
}

#[test]
fn run_panics_at_end_of_input() {
    let (directory, file) = source_file("eof", GREETING);
    let output = morrow(&directory, &["run", file.to_str().unwrap()], "");
    assert_eq!(output.status.code(), Some(101));
    assert!(stdout(&output).starts_with("What's your name? "));
    assert!(
        stderr(&output).contains("input: unexpected end of input"),
        "stderr: {}",
        stderr(&output)
    );
}

#[test]
fn read_line_read_all_and_stream_capabilities_work() {
    let source = r#"
fn main(stdin: Stdin, stdout: Stdout, stderr: Stderr) {
    stdout.write("line: ")
    let first = stdin.readLine() ?? "none"
    stdout.writeLine("first {first}")
    let rest = readAll()
    stdout.writeLine("rest {rest}")
    eprint("warn")
    eprint("ing")
}
"#;
    let (directory, file) = source_file("capabilities", source);
    let output = morrow(&directory, &["run", file.to_str().unwrap()], "Ada\nmore");
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(stdout(&output), "line: first Ada\nrest more\n");
    assert_eq!(stderr(&output), "warning");
}

#[test]
fn vm_and_fused_programs_receive_the_same_stdin() {
    let (directory, file) = source_file("models", GREETING);
    let path = file.to_str().unwrap();
    let image = directory.join("greeting.mbc");
    let build = morrow(
        &directory,
        &["build", "--bytecode", path, "-o", image.to_str().unwrap()],
        "",
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let vm = morrow(&directory, &["vm", image.to_str().unwrap()], "Grace\n");
    assert!(vm.status.success(), "stderr: {}", stderr(&vm));
    assert_eq!(stdout(&vm), "What's your name? Hello, Grace!\n");

    let fused = directory.join("greeting-fused");
    let build = morrow(
        &directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
        "",
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let home = directory.join(".home");
    let mut child = Command::new(&fused)
        .current_dir(&directory)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run fused executable");
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(b"Linus\n");
    }
    let run = child.wait_with_output().unwrap();
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert_eq!(stdout(&run), "What's your name? Hello, Linus!\n");
}

#[test]
fn std_io_helpers_are_forbidden_in_pure_functions() {
    let source = "fn ask() -> Text pure { return input(\"Name: \") }\nfn main() { print(ask()) }\n";
    let (directory, file) = source_file("pure", source);
    let output = morrow(&directory, &["check", file.to_str().unwrap()], "");
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("error[E010]"),
        "{}",
        stderr(&output)
    );

    for helper in [
        "let line = readLine()",
        "let text = readAll()",
        "let name: Text = input(\"Name: \")",
        "write(\"x\")",
        "writeLine(\"x\")",
        "println(\"x\")",
        "eprint(\"x\")",
        "flush()",
    ] {
        let source = format!("fn ask() pure {{ {helper} }}\nfn main() {{}}\n");
        let (directory, file) = source_file("pure-helper", &source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()], "");
        assert!(
            stderr(&output).contains("error[E010]"),
            "{helper}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn input_checks_prompt_type_and_argument_count() {
    let source = "fn main() { let name = input(1) }\n";
    let (directory, file) = source_file("prompt", source);
    let output = morrow(&directory, &["check", file.to_str().unwrap()], "");
    assert!(
        stderr(&output).contains("error[T030]"),
        "{}",
        stderr(&output)
    );

    let source = "fn main() { let name = input(\"a\", \"b\") }\n";
    let (directory, file) = source_file("arity", source);
    let output = morrow(&directory, &["check", file.to_str().unwrap()], "");
    assert!(
        stderr(&output).contains("error[T031]"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn native_backend_builds_std_io_input_without_n001() {
    let (directory, file) = source_file("native", GREETING);
    let output = directory.join("greeting");
    let build = morrow(
        &directory,
        &[
            "build",
            file.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ],
        "",
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let interpreted = morrow(&directory, &["run", file.to_str().unwrap()], "Ada\r\n");
    assert!(
        interpreted.status.success(),
        "stderr: {}",
        stderr(&interpreted)
    );
    let mut child = Command::new(&output)
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run native executable");
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(b"Ada\r\n");
    }
    let run = child.wait_with_output().unwrap();
    assert!(run.status.success(), "stderr: {}", stderr(&run));
    assert_eq!(stdout(&run), stdout(&interpreted));
}
