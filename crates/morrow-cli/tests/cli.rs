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

fn build(directory: &Path, args: &[&str]) -> Output {
    let output = morrow()
        .args(args)
        .current_dir(repo_root())
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"));
    let _ = directory;
    output
}

fn program(path: &Path, args: &[&str]) -> Output {
    Command::new(path)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run {}: {error}", path.display()))
}

#[test]
fn all_four_execution_models_print_the_same_output() {
    let directory = temp_project();
    let source = repo_root().join("examples/models.morrow");
    let source = source.display().to_string();
    let expected = std::fs::read_to_string(repo_root().join("examples/expected/models.out"))
        .expect("expected output");

    let interpreted = run(&["run", &source]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    assert_eq!(stdout(&interpreted), expected, "interpreter");

    let bytecode = directory.join("models.mbc");
    let built = build(
        &directory,
        &[
            "build",
            "--bytecode",
            &source,
            "-o",
            bytecode.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let vm = morrow()
        .args(["vm", bytecode.to_str().unwrap()])
        .output()
        .expect("vm");
    assert!(vm.status.success(), "{}", stderr(&vm));
    assert_eq!(stdout(&vm), expected, "bytecode VM");

    let fused = directory.join("models-fused");
    let built = build(
        &directory,
        &["build", "--fused", &source, "-o", fused.to_str().unwrap()],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let fused_run = program(&fused, &[]);
    assert!(fused_run.status.success(), "{}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), expected, "fused executable");

    let native = directory.join("models-native");
    let built = build(
        &directory,
        &["build", &source, "-O2", "-o", native.to_str().unwrap()],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let native_run = program(&native, &[]);
    assert!(native_run.status.success(), "{}", stderr(&native_run));
    assert_eq!(stdout(&native_run), expected, "native executable");

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn fused_and_vm_programs_take_the_same_arguments_as_the_interpreter() {
    let directory = temp_project();
    let source = repo_root().join("examples/args.morrow");
    let source = source.display().to_string();
    let expected = "argument count: 2\n0: alpha\n1: beta\n";

    let interpreted = run(&["run", &source, "alpha", "beta"]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    assert_eq!(stdout(&interpreted), expected);

    let bytecode = directory.join("args.mbc");
    let built = build(
        &directory,
        &[
            "build",
            "--bytecode",
            &source,
            "-o",
            bytecode.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let vm = morrow()
        .args(["vm", bytecode.to_str().unwrap(), "alpha", "beta"])
        .output()
        .expect("vm");
    assert_eq!(stdout(&vm), expected);

    let fused = directory.join("args-fused");
    let built = build(
        &directory,
        &["build", "--fused", &source, "-o", fused.to_str().unwrap()],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let fused_run = program(&fused, &["alpha", "beta"]);
    assert_eq!(stdout(&fused_run), expected);

    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn fused_executable_embeds_assets() {
    let directory = temp_project();
    let source = repo_root().join("examples/assets.morrow");
    let asset = repo_root().join("examples/words.txt");
    let fused = directory.join("assets-app");
    let built = build(
        &directory,
        &[
            "build",
            "--fused",
            source.to_str().unwrap(),
            "--asset",
            asset.to_str().unwrap(),
            "-o",
            fused.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let run = program(&fused, &[]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(
        stdout(&run),
        "assets: words.txt\nwords: 16\nmissing: false\n"
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_backend_refuses_unsupported_features_instead_of_miscompiling() {
    let directory = temp_project();
    let source = repo_root().join("examples/maps.morrow");
    let output = directory.join("maps-native");
    let built = build(
        &directory,
        &[
            "build",
            source.to_str().unwrap(),
            "-o",
            output.to_str().unwrap(),
        ],
    );
    assert_eq!(built.status.code(), Some(1));
    let text = stderr(&built);
    assert!(text.contains("N001"), "{text}");
    assert!(text.contains("morrow build --fused"), "{text}");
    assert!(!output.exists(), "no executable should be written");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn bytecode_images_are_versioned_and_corruption_is_rejected() {
    let directory = temp_project();
    let source = repo_root().join("examples/hello.morrow");
    let image = directory.join("hello.mbc");
    let built = build(
        &directory,
        &[
            "build",
            "--bytecode",
            source.to_str().unwrap(),
            "-o",
            image.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let mut bytes = std::fs::read(&image).expect("image");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    let damaged = directory.join("damaged.mbc");
    std::fs::write(&damaged, bytes).unwrap();
    let vm = morrow()
        .args(["vm", damaged.to_str().unwrap()])
        .output()
        .expect("vm");
    assert_eq!(vm.status.code(), Some(1));
    assert!(stderr(&vm).contains("checksum"), "{}", stderr(&vm));

    std::fs::write(&damaged, b"not a Morrow image").unwrap();
    let vm = morrow()
        .args(["vm", damaged.to_str().unwrap()])
        .output()
        .expect("vm");
    assert_eq!(vm.status.code(), Some(1));
    assert!(
        stderr(&vm).contains("not a Morrow bytecode image"),
        "{}",
        stderr(&vm)
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn target_list_and_optimisation_levels_are_available() {
    let output = run(&["target", "list"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(text.contains("x86_64-linux-gnu"), "{text}");
    assert!(text.contains("host:"), "{text}");

    let shown = run(&["target", "show", "aarch64-linux-gnu"]);
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(stdout(&shown).contains("aarch64-linux-gnu"));

    let directory = temp_project();
    let source = repo_root().join("examples/hello.morrow");
    for level in ["-O0", "-O2", "-Oz"] {
        let output = directory.join(format!("hello{}", level.replace('-', "")));
        let built = build(
            &directory,
            &[
                "build",
                source.to_str().unwrap(),
                level,
                "-o",
                output.to_str().unwrap(),
            ],
        );
        assert!(built.status.success(), "{}: {}", level, stderr(&built));
        assert_eq!(stdout(&program(&output, &[])), "Hello from Morrow!\n");
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn bytecode_vm_matches_the_interpreter_for_every_manifest_program() {
    let directory = temp_project();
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
        let (name, mode, args, expected_path) = (fields[0], fields[1], fields[2], fields[3]);
        if mode != "run" {
            continue;
        }
        let source = repo_root().join(format!("examples/{name}.morrow"));
        let image = directory.join(format!("{name}.mbc"));
        let built = build(
            &directory,
            &[
                "build",
                "--bytecode",
                source.to_str().unwrap(),
                "-o",
                image.to_str().unwrap(),
            ],
        );
        assert!(built.status.success(), "{name}: {}", stderr(&built));
        let mut command = morrow();
        command.current_dir(repo_root());
        command.args(["vm", image.to_str().unwrap()]);
        if args != "-" {
            command.args(args.split_whitespace());
        }
        let output = command.output().expect("vm");
        assert!(output.status.success(), "{name}: {}", stderr(&output));
        let expected = std::fs::read_to_string(repo_root().join(expected_path))
            .unwrap_or_else(|error| panic!("{expected_path}: {error}"));
        assert_eq!(stdout(&output), expected, "{name} differs under the VM");
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} programs checked");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_core_examples_match_the_interpreter() {
    let directory = temp_project();
    for name in ["hello", "fizzbuzz", "functions", "models"] {
        let source = repo_root().join(format!("examples/{name}.morrow"));
        let expected = run(&["run", source.to_str().unwrap()]);
        assert!(expected.status.success(), "{}", stderr(&expected));
        let output = directory.join(format!("{name}-native"));
        let built = build(
            &directory,
            &[
                "build",
                source.to_str().unwrap(),
                "-O2",
                "-o",
                output.to_str().unwrap(),
            ],
        );
        assert!(built.status.success(), "{name}: {}", stderr(&built));
        let native = program(&output, &[]);
        assert!(native.status.success(), "{name}: {}", stderr(&native));
        assert_eq!(
            stdout(&native),
            stdout(&expected),
            "{name} differs natively"
        );
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_float_text_matches_the_interpreter() {
    let directory = temp_project();
    let source = directory.join("floats.morrow");
    std::fs::write(
        &source,
        "fn main() {\n    print(1.0)\n    print(37.0)\n    print(1.75)\n    print(0.0000001)\n    print(1.2345678901234567)\n    print(123456789012345678.0)\n    print(1e300)\n}\n",
    )
    .unwrap();
    let interpreted = run(&["run", source.to_str().unwrap()]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    let native = directory.join("floats-native");
    let built = build(
        &directory,
        &[
            "build",
            source.to_str().unwrap(),
            "-O2",
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let executed = program(&native, &[]);
    assert!(executed.status.success(), "{}", stderr(&executed));
    assert_eq!(stdout(&executed), stdout(&interpreted));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_checked_arithmetic_matches_the_interpreter() {
    let directory = temp_project();
    for (name, body, message) in [
        ("divide", "print(1 / 0)", "panic: integer division by zero"),
        (
            "overflow",
            "print(9223372036854775807 + 1)",
            "panic: integer overflow",
        ),
    ] {
        let source = directory.join(format!("{name}.morrow"));
        std::fs::write(&source, format!("fn main() {{\n    {body}\n}}\n")).unwrap();
        let interpreted = run(&["run", source.to_str().unwrap()]);
        assert_eq!(interpreted.status.code(), Some(101), "{name}");
        assert!(
            stderr(&interpreted).contains(message),
            "{}",
            stderr(&interpreted)
        );
        let native = directory.join(format!("{name}-native"));
        let built = build(
            &directory,
            &[
                "build",
                source.to_str().unwrap(),
                "-O2",
                "-o",
                native.to_str().unwrap(),
            ],
        );
        assert!(built.status.success(), "{}", stderr(&built));
        let executed = program(&native, &[]);
        assert_eq!(executed.status.code(), Some(101), "{name}");
        assert_eq!(stderr(&executed), stderr(&interpreted), "{name}");
        assert_eq!(stdout(&executed), stdout(&interpreted), "{name}");
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_loop_shadowing_restores_the_outer_binding() {
    let directory = temp_project();
    let source = directory.join("shadow.morrow");
    std::fs::write(
        &source,
        "fn main() {\n    let i = 7\n    for i in 0..2 { print(i) }\n    print(i)\n}\n",
    )
    .unwrap();
    let interpreted = run(&["run", source.to_str().unwrap()]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    let native = directory.join("shadow-native");
    let built = build(
        &directory,
        &[
            "build",
            source.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let executed = program(&native, &[]);
    assert!(executed.status.success(), "{}", stderr(&executed));
    assert_eq!(stdout(&executed), stdout(&interpreted));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn native_text_keeps_embedded_nul_bytes() {
    let directory = temp_project();
    let source = directory.join("nul.morrow");
    std::fs::write(&source, "fn main() {\n    print(\"a\\0b\")\n}\n").unwrap();
    let interpreted = run(&["run", source.to_str().unwrap()]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    let native = directory.join("nul-native");
    let built = build(
        &directory,
        &[
            "build",
            source.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let executed = program(&native, &[]);
    assert!(executed.status.success(), "{}", stderr(&executed));
    assert_eq!(executed.stdout, interpreted.stdout);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn mixed_numeric_literals_are_rejected_everywhere() {
    let directory = temp_project();
    let source = directory.join("mixed.morrow");
    std::fs::write(&source, "fn main() {\n    print(2.0 + 1)\n}\n").unwrap();
    let interpreted = run(&["run", source.to_str().unwrap()]);
    assert_eq!(interpreted.status.code(), Some(1));
    assert!(stderr(&interpreted).contains("expected `Float`, found `Int`"));
    let native = directory.join("mixed-native");
    let built = build(
        &directory,
        &[
            "build",
            source.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert_eq!(built.status.code(), Some(1));
    assert!(!native.exists());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn corrupt_fused_executable_reports_an_error() {
    let directory = temp_project();
    let source = repo_root().join("examples/hello.morrow");
    let fused = directory.join("hello-fused");
    let built = build(
        &directory,
        &[
            "build",
            "--fused",
            source.to_str().unwrap(),
            "-o",
            fused.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", stderr(&built));
    let mut bytes = std::fs::read(&fused).unwrap();
    let last_payload = bytes.len() - morrow_cli::FUSED_FOOTER_LEN - 1;
    bytes[last_payload] ^= 0xff;
    std::fs::write(&fused, bytes).unwrap();
    let executed = program(&fused, &[]);
    assert_eq!(executed.status.code(), Some(1));
    assert!(
        stderr(&executed).contains("corrupt"),
        "{}",
        stderr(&executed)
    );
    let _ = std::fs::remove_dir_all(directory);
}
