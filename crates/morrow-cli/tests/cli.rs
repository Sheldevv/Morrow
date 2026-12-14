//! End-to-end tests: they run the real `morrow` binary on real source files.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn morrow() -> Command {
    Command::new(env!("CARGO_BIN_EXE_morrow"))
}

fn run(args: &[&str]) -> Output {
    morrow()
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("run morrow")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn temp_project() -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory =
        std::env::temp_dir().join(format!("morrow-cli-test-{}-{}", std::process::id(), index));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp dir");
    directory
}

#[test]
fn runs_hello_world() {
    let output = run(&["run", "examples/hello.morrow"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Hello from Morrow!\n");
}

#[test]
fn runs_every_manifest_example() {
    let manifest = std::fs::read_to_string(repo_root().join("examples/manifest.tsv"))
        .expect("examples/manifest.tsv");
    let mut checked = 0;
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 4, "bad manifest line: {line}");
        let (name, mode, args) = (fields[0], fields[1], fields[2]);
        let path = format!("examples/{name}.morrow");
        let mut command = morrow();
        command.arg(mode).arg(&path).current_dir(repo_root());
        if mode == "run" && args != "-" {
            command.arg("--");
            command.args(args.split_whitespace());
        }
        let output = command.output().expect("run example");
        assert!(
            output.status.success(),
            "{path} ({mode}) failed:\nstdout: {}\nstderr: {}",
            stdout(&output),
            stderr(&output)
        );
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} examples in the manifest");
}

#[test]
fn example_outputs_are_exact() {
    let output = run(&["run", "examples/structs.morrow"]);
    assert_eq!(stdout(&output), "25\n(5, 3)\n(1, 1)\n");

    let output = run(&["run", "examples/wordcount.morrow"]);
    assert_eq!(
        stdout(&output),
        "distinct words: 13\nmorrow appears 2 times\n"
    );

    let output = run(&["run", "examples/errors.morrow"]);
    assert_eq!(
        stdout(&output),
        "using default after ConfigError.MissingPort\n8080 -1\n"
    );
}

#[test]
fn test_command_runs_each_test() {
    let output = run(&["test", "examples/tests.morrow"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("test addWorks ... ok"), "{text}");
    assert!(text.contains("test addHandlesNegatives ... ok"), "{text}");
    assert!(text.contains("2 passed"), "{text}");
}

#[test]
fn args_capability_passes_program_arguments() {
    let output = run(&["run", "examples/args.morrow", "--", "alpha", "beta"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "argument count: 2\n0: alpha\n1: beta\n");
}

#[test]
fn check_reports_unknown_name_with_code() {
    let directory = temp_project();
    let path = directory.join("bad.morrow");
    std::fs::write(&path, "fn main() {\n    print(missing)\n}\n").unwrap();
    let output = morrow()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("check");
    assert_eq!(output.status.code(), Some(1));
    let text = stderr(&output);
    assert!(text.contains("error[T011]"), "{text}");
    assert!(text.contains("unknown name `missing`"), "{text}");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn check_rejects_a_forged_capability() {
    let directory = temp_project();
    let path = directory.join("forge.morrow");
    std::fs::write(
        &path,
        "fn forge() -> Fs {\n    var fake: Fs\n    return fake\n}\nfn main() {}\n",
    )
    .unwrap();
    let output = morrow()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("check");
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("T033"), "{}", stderr(&output));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn check_rejects_aliased_views() {
    let directory = temp_project();
    let path = directory.join("alias.morrow");
    std::fs::write(
        &path,
        "type P = { x: Int }\nfn touch(a: mut P, b: &P) {}\nfn main() {\n    var p = P { x: 1 }\n    touch(p, p)\n}\n",
    )
    .unwrap();
    let output = morrow()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("check");
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("M030"), "{}", stderr(&output));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn check_rejects_write_through_read_view() {
    let directory = temp_project();
    let path = directory.join("view.morrow");
    std::fs::write(
        &path,
        "type P = { x: Int }\nfn bump(p: &P) { p.x = 1 }\nfn main() {}\n",
    )
    .unwrap();
    let output = morrow()
        .args(["check", path.to_str().unwrap()])
        .output()
        .expect("check");
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("M020"), "{}", stderr(&output));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn new_creates_a_project_that_runs() {
    let directory = temp_project();
    let output = morrow()
        .args(["new", "demo"])
        .current_dir(&directory)
        .output()
        .expect("new");
    assert!(output.status.success(), "{}", stderr(&output));
    let project = directory.join("demo");
    assert!(project.join("morrow.toml").exists());
    assert!(project.join("src/main.morrow").exists());
    let output = morrow()
        .arg("run")
        .current_dir(&project)
        .output()
        .expect("run");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Hello from Morrow!\n");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn runtime_error_exits_with_one() {
    let directory = temp_project();
    let path = directory.join("boom.morrow");
    std::fs::write(&path, "fn main() {\n    panic(\"boom\")\n}\n").unwrap();
    let output = morrow()
        .args(["run", path.to_str().unwrap()])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(101));
    assert!(
        stderr(&output).contains("panic: boom"),
        "{}",
        stderr(&output)
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn audit_reports_main_capabilities() {
    let output = run(&["audit", "examples/wordcount.morrow"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("capabilities: Fs"),
        "{}",
        stdout(&output)
    );
}
