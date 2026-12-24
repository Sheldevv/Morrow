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

fn ensure_example_output_dir() {
    std::fs::create_dir_all(repo_root().join("target")).expect("create target directory");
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
    ensure_example_output_dir();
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

fn run_in(directory: &Path, args: &[&str]) -> Output {
    morrow()
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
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
fn native_backend_builds_maps_and_refuses_unsupported_contracts() {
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
    assert!(built.status.success(), "{}", stderr(&built));
    let interpreted = build(&directory, &["run", source.to_str().unwrap()]);
    assert!(interpreted.status.success(), "{}", stderr(&interpreted));
    let run = std::process::Command::new(&output)
        .current_dir(&directory)
        .output()
        .expect("run native maps example");
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&interpreted.stdout)
    );

    let contract = directory.join("contract.morrow");
    std::fs::write(
        &contract,
        "fn positive(x: Int) -> Int requires x > 0 { return x }\nfn main() { print(positive(1)) }\n",
    )
    .unwrap();
    let output = directory.join("contract-native");
    let built = build(
        &directory,
        &[
            "build",
            contract.to_str().unwrap(),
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
    ensure_example_output_dir();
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
fn fused_executable_drops_debug_symbols_and_reports_a_lost_payload() {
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
    let run = program(&fused, &[]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "Hello from Morrow!\n");

    // The host is stripped before the payload goes in, so the program is
    // smaller than the compiler it was built from.
    let compiler = std::fs::metadata(env!("CARGO_BIN_EXE_morrow"))
        .unwrap()
        .len();
    let program_size = std::fs::metadata(&fused).unwrap().len();
    assert!(
        program_size < compiler,
        "fused program {program_size} bytes, compiler {compiler} bytes"
    );

    // `strip` and `upx` rewrite a file from its sections and drop trailing
    // data. The result must say the payload is gone, not start the compiler.
    let mut bytes = std::fs::read(&fused).unwrap();
    let footer = bytes.len() - morrow_cli::FUSED_FOOTER_LEN;
    let base = u64::from_le_bytes(bytes[footer + 16..footer + 24].try_into().unwrap()) as usize;
    bytes.truncate(base);
    std::fs::write(&fused, bytes).unwrap();
    let stripped = program(&fused, &[]);
    assert_eq!(stripped.status.code(), Some(1));
    assert!(
        stderr(&stripped).contains("no Morrow payload"),
        "{}",
        stderr(&stripped)
    );
    assert!(
        stdout(&stripped).is_empty(),
        "the CLI must not print help: {}",
        stdout(&stripped)
    );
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

#[test]
fn package_command_builds_a_verified_archive_with_headers_and_resources() {
    let directory = temp_project();
    let project = directory.join("demo");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(project.join("resources")).unwrap();
    std::fs::write(
        project.join("morrow.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nkind = \"application\"\ndescription = \"Demo\"\n",
    )
    .unwrap();
    std::fs::write(
        project.join("src/main.morrow"),
        "/**\n * Adds two numbers.\n * @param {Int} a - First.\n * @param {Int} b - Second.\n * @returns {Int} Sum.\n */\npub fn add(a: Int, b: Int) -> Int = a + b\n\nfn main() { print(add(2, 3)) }\n",
    )
    .unwrap();
    std::fs::write(project.join("resources/hello.txt"), "hello\n").unwrap();

    let packaged = run_in(&project, &["package", "."]);
    assert!(packaged.status.success(), "{}", stderr(&packaged));
    let archive = project.join("demo-0.1.0.mpk");
    assert!(archive.is_file());

    let inspected = run_in(
        &project,
        &["inspect", archive.to_str().unwrap(), "--verify", "--list"],
    );
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let output = stdout(&inspected);
    assert!(output.contains("package: demo 0.1.0"));
    assert!(output.contains("bytecode/main.mbc"));
    assert!(output.contains("headers/demo.mh"));
    assert!(output.contains("resources/hello.txt"));
    assert!(output.contains("manifest"));
    let vm = run_in(&project, &["vm", archive.to_str().unwrap()]);
    assert!(vm.status.success(), "{}", stderr(&vm));
    assert_eq!(stdout(&vm), "5\n");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn package_dependencies_can_be_nested_or_extracted() {
    let directory = temp_project();
    let dependency = directory.join("colors");
    std::fs::create_dir_all(dependency.join("src")).unwrap();
    std::fs::write(
        dependency.join("morrow.toml"),
        "[package]\nname = \"colors\"\nversion = \"1.2.0\"\nkind = \"library\"\n",
    )
    .unwrap();
    std::fs::write(
        dependency.join("src/lib.morrow"),
        "pub fn red() -> Int = 1\n",
    )
    .unwrap();
    let app = directory.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("src/main.morrow"), "fn main() { print(1) }\n").unwrap();
    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies.colors]\npath = \"../colors\"\nrepresentation = \"nested\"\n",
    )
    .unwrap();

    let nested = run_in(&app, &["package", ".", "--out", "nested.mpk"]);
    assert!(nested.status.success(), "{}", stderr(&nested));
    let inspected = run_in(&app, &["inspect", "nested.mpk", "--list"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    assert!(stdout(&inspected).contains("dependencies/colors.mpk"));

    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies.colors]\npath = \"../colors\"\nrepresentation = \"extracted\"\n",
    )
    .unwrap();
    let extracted = run_in(&app, &["package", ".", "--out", "extracted.mpk"]);
    assert!(extracted.status.success(), "{}", stderr(&extracted));
    let inspected = run_in(&app, &["inspect", "extracted.mpk", "--list"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let output = stdout(&inspected);
    assert!(output.contains("dependencies/colors/manifest"));
    assert!(output.contains("dependencies/colors/bytecode/lib.mbc"));
    assert!(!output.contains("dependencies/colors.mpk"));

    // Hybrid: one dependency nested, one extracted, same archive.
    let audio = directory.join("audio");
    std::fs::create_dir_all(audio.join("src")).unwrap();
    std::fs::write(
        audio.join("morrow.toml"),
        "[package]\nname = \"audio\"\nversion = \"1.0.0\"\nkind = \"library\"\n",
    )
    .unwrap();
    std::fs::write(audio.join("src/lib.morrow"), "pub fn beep() -> Int = 2\n").unwrap();
    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies.colors]\npath = \"../colors\"\nrepresentation = \"nested\"\n\n[dependencies.audio]\npath = \"../audio\"\nrepresentation = \"extracted\"\n",
    )
    .unwrap();
    let hybrid = run_in(&app, &["package", ".", "--out", "hybrid.mpk"]);
    assert!(hybrid.status.success(), "{}", stderr(&hybrid));
    let inspected = run_in(&app, &["inspect", "hybrid.mpk", "--list", "--verify"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let output = stdout(&inspected);
    assert!(output.contains("dependencies/colors.mpk"), "{output}");
    assert!(output.contains("dependencies/audio/manifest"), "{output}");
    assert!(!output.contains("dependencies/audio.mpk"), "{output}");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn add_install_and_remove_use_a_local_path_dependency() {
    let directory = temp_project();
    let dependency = directory.join("math");
    std::fs::create_dir_all(dependency.join("src")).unwrap();
    std::fs::write(
        dependency.join("morrow.toml"),
        "[package]\nname = \"math\"\nversion = \"0.2.0\"\nkind = \"library\"\n",
    )
    .unwrap();
    std::fs::write(
        dependency.join("src/lib.morrow"),
        "pub fn one() -> Int = 1\n",
    )
    .unwrap();
    let app = directory.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("src/main.morrow"), "fn main() { print(1) }\n").unwrap();
    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    )
    .unwrap();

    let added = run_in(&app, &["add", "--path", dependency.to_str().unwrap()]);
    assert!(added.status.success(), "{}", stderr(&added));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("math"));
    let installed = run_in(&app, &["install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert!(app.join("morrow.lock").is_file());
    assert!(app.join(".morrow/packages/math.mpk").is_file());
    let removed = run_in(&app, &["remove", "math"]);
    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(!std::fs::read_to_string(app.join("morrow.toml"))
        .unwrap()
        .contains("math"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn publish_and_search_use_a_local_registry() {
    let directory = temp_project();
    let app = directory.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"published\"\nversion = \"0.3.0\"\nkind = \"application\"\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.morrow"), "fn main() { print(1) }\n").unwrap();
    let registry = directory.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    let published = run_in(
        &app,
        &["publish", ".", "--registry", registry.to_str().unwrap()],
    );
    assert!(published.status.success(), "{}", stderr(&published));
    assert!(registry.join("published-0.3.0.mpk").is_file());
    let searched = run_in(
        &app,
        &[
            "search",
            "published",
            "--registry",
            registry.to_str().unwrap(),
        ],
    );
    assert!(searched.status.success(), "{}", stderr(&searched));
    assert!(stdout(&searched).contains("published 0.3.0"));
    let again = run_in(
        &app,
        &["publish", ".", "--registry", registry.to_str().unwrap()],
    );
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("immutable"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn doc_emits_a_machine_readable_header_with_jsdoc() {
    let directory = temp_project();
    std::fs::create_dir_all(directory.join("src")).unwrap();
    std::fs::write(
        directory.join("morrow.toml"),
        "[package]\nname = \"docdemo\"\nversion = \"0.5.0\"\nkind = \"library\"\n",
    )
    .unwrap();
    let source = directory.join("src/api.morrow");
    std::fs::write(
        &source,
        "/**\n * Adds two numbers.\n * @param {Int} a - First number.\n * @param {Int} b - Second number.\n * @returns {Int} The sum.\n * @since 0.1.0\n */\npub fn add(a: Int, b: Int) -> Int = a + b\n",
    )
    .unwrap();
    let output = run(&["doc", source.to_str().unwrap(), "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let json = stdout(&output);
    assert!(json.contains("\"name\": \"docdemo\""));
    assert!(json.contains("\"version\": \"0.5.0\""));
    assert!(json.contains("\"name\": \"add\""));
    assert!(json.contains("\"summary\": \"Adds two numbers.\""));
    assert!(json.contains("\"params\""));
    assert!(json.contains("\"since\": \"0.1.0\""));
    let _ = std::fs::remove_dir_all(directory);
}

#[cfg(unix)]
#[test]
fn plugin_install_does_not_execute_and_dispatch_checks_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let directory = temp_project();
    let plugin = directory.join("plugin");
    std::fs::create_dir_all(plugin.join("bin")).unwrap();
    std::fs::write(
        plugin.join("plugin.toml"),
        "[plugin]\nname = \"hello\"\nversion = \"0.1.0\"\napi = 1\nentry = \"bin/hello\"\ndescription = \"Test plugin\"\npermissions = [\"project-read\"]\n",
    )
    .unwrap();
    let entry = plugin.join("bin/hello");
    std::fs::write(
        &entry,
        "#!/bin/sh\necho run >> \"$MORROW_PROJECT_DIR/marker\"\necho \"plugin:$MORROW_PLUGIN_NAME $*\"\n",
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&entry).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&entry, permissions).unwrap();
    let home = directory.join("home");
    let project = directory.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[plugins]\ngrant = [\"project-read\"]\n",
    )
    .unwrap();

    let installed = morrow()
        .env("MORROW_PLUGIN_HOME", &home)
        .args(["plugin", "install", plugin.to_str().unwrap()])
        .current_dir(repo_root())
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert!(
        !project.join("marker").exists(),
        "install executed the plugin"
    );

    let run_plugin = morrow()
        .env("MORROW_PLUGIN_HOME", &home)
        .args(["hello", "build"])
        .current_dir(&project)
        .output()
        .unwrap();
    assert!(run_plugin.status.success(), "{}", stderr(&run_plugin));
    assert_eq!(stdout(&run_plugin), "plugin:hello build\n");
    assert!(project.join("marker").is_file());

    std::fs::write(
        project.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    )
    .unwrap();
    let refused = morrow()
        .env("MORROW_PLUGIN_HOME", &home)
        .args(["hello", "build"])
        .current_dir(&project)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    assert!(stderr(&refused).contains("permission"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn new_project_manifest_names_its_project_kind() {
    let directory = temp_project();
    let output = morrow()
        .args(["new", "app"])
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let manifest = std::fs::read_to_string(directory.join("app/morrow.toml")).unwrap();
    assert!(manifest.contains("kind = \"application\""));
    assert!(manifest.contains(&format!("version = \"{}\"", env!("CARGO_PKG_VERSION"))));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn new_supports_library_native_and_toolchain_projects() {
    let directory = temp_project();
    for (flag, kind, source) in [
        ("--lib", "library", "src/lib.morrow"),
        ("--native-library", "native-library", "headers"),
        ("--toolchain", "toolchain", "toolchain.toml"),
    ] {
        let name = format!("project-{}", kind);
        let output = morrow()
            .args(["new", flag, &name])
            .current_dir(&directory)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        let manifest = std::fs::read_to_string(directory.join(&name).join("morrow.toml")).unwrap();
        assert!(manifest.contains(&format!("kind = \"{kind}\"")));
        assert!(directory.join(&name).join(source).exists());
        if kind == "native-library" {
            let native = directory.join(&name).join("native/linux-x86_64");
            std::fs::create_dir_all(&native).unwrap();
            std::fs::write(native.join("libexample.a"), b"archive").unwrap();
        }
        let packaged = morrow()
            .args(["package", &name])
            .current_dir(&directory)
            .output()
            .unwrap();
        assert!(packaged.status.success(), "{}", stderr(&packaged));
        let inspected = morrow()
            .args([
                "inspect",
                &format!("{name}/{name}-{}.mpk", env!("CARGO_PKG_VERSION")),
                "--list",
            ])
            .current_dir(&directory)
            .output()
            .unwrap();
        assert!(inspected.status.success(), "{}", stderr(&inspected));
        let entries = stdout(&inspected);
        match kind {
            "library" => assert!(entries.contains("headers/project-library.mh"), "{entries}"),
            "native-library" => assert!(
                entries.contains("native/linux-x86_64/libexample.a"),
                "{entries}"
            ),
            "toolchain" => assert!(entries.contains("bin/project-toolchain"), "{entries}"),
            _ => {}
        }
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn doc_reports_a_documented_type_mismatch() {
    let directory = temp_project();
    let source = directory.join("bad.morrow");
    std::fs::write(
        &source,
        "/**\n * @param {Text} a - Wrong type.\n * @returns {Text} Wrong return.\n */\npub fn add(a: Int) -> Int = a\n",
    )
    .unwrap();
    let output = run(&["doc", source.to_str().unwrap(), "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("D001"));
    assert!(stderr(&output).contains("Text"));
    assert!(stderr(&output).contains("Int"));
    assert!(stderr(&output).contains("return type"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn update_refreshes_a_registry_dependency_and_the_lockfile() {
    let directory = temp_project();
    let registry = directory.join("registry");
    std::fs::create_dir_all(&registry).unwrap();
    let publish = |version: &str| {
        let library = directory.join(format!("graphics-{version}"));
        std::fs::create_dir_all(library.join("src")).unwrap();
        std::fs::write(
            library.join("morrow.toml"),
            format!(
                "[package]\nname = \"graphics\"\nversion = \"{version}\"\nkind = \"library\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            library.join("src/lib.morrow"),
            "pub fn width() -> Int = 10\n",
        )
        .unwrap();
        let published = run_in(
            &library,
            &["publish", ".", "--registry", registry.to_str().unwrap()],
        );
        assert!(published.status.success(), "{}", stderr(&published));
    };
    publish("0.1.0");
    let app = directory.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("morrow.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.morrow"), "fn main() { print(1) }\n").unwrap();
    let added = run_in(
        &app,
        &["add", "graphics", "--registry", registry.to_str().unwrap()],
    );
    assert!(added.status.success(), "{}", stderr(&added));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("^0.1.0"), "{manifest}");
    let installed = run_in(&app, &["install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("version = \"0.1.0\""), "{lock}");
    publish("0.2.0");
    let reinstalled = run_in(&app, &["install"]);
    assert!(reinstalled.status.success(), "{}", stderr(&reinstalled));
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("version = \"0.1.0\""), "{lock}");
    let updated = run_in(&app, &["update", "--registry", registry.to_str().unwrap()]);
    assert!(updated.status.success(), "{}", stderr(&updated));
    let manifest = std::fs::read_to_string(app.join("morrow.toml")).unwrap();
    assert!(manifest.contains("^0.2.0"), "{manifest}");
    let lock = std::fs::read_to_string(app.join("morrow.lock")).unwrap();
    assert!(lock.contains("version = \"0.2.0\""), "{lock}");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn shipped_example_projects_package_and_document() {
    let repository = repo_root();
    let directory = temp_project();

    let library = repository.join("examples/morrow-library");
    let archive = directory.join("geometry.mpk");
    let packaged = run_in(
        &library,
        &["package", ".", "--out", archive.to_str().unwrap()],
    );
    assert!(packaged.status.success(), "{}", stderr(&packaged));
    let inspected = run(&["inspect", archive.to_str().unwrap(), "--list", "--verify"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let entries = stdout(&inspected);
    assert!(entries.contains("kind: library"), "{entries}");
    assert!(entries.contains("bytecode/lib.mbc"), "{entries}");
    assert!(entries.contains("headers/geometry.mh"), "{entries}");
    assert!(entries.contains("docs/geometry.md"), "{entries}");
    let documented = run(&["doc", library.join("src/lib.morrow").to_str().unwrap()]);
    assert!(documented.status.success(), "{}", stderr(&documented));
    assert!(
        stdout(&documented).contains("fn Rect.area"),
        "{}",
        stdout(&documented)
    );

    // The C example packages its header without running build.sh. A built
    // archive appears under native/ only after the C compiler has run.
    let c_library = repository.join("examples/c-library");
    let archive = directory.join("morrowmath.mpk");
    let packaged = run_in(
        &c_library,
        &["package", ".", "--out", archive.to_str().unwrap()],
    );
    assert!(packaged.status.success(), "{}", stderr(&packaged));
    let inspected = run(&["inspect", archive.to_str().unwrap(), "--list", "--verify"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let entries = stdout(&inspected);
    assert!(entries.contains("kind: native-library"), "{entries}");
    assert!(entries.contains("headers/morrowmath.h"), "{entries}");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn language_server_serves_diagnostics_hover_and_completion() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;

    fn escape(text: &str) -> String {
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    }

    fn send(stdin: &mut impl Write, body: &str) {
        write!(stdin, "Content-Length: {}\r\n\r\n{}", body.len(), body).expect("write message");
        stdin.flush().expect("flush message");
    }

    fn receive(reader: &mut impl BufRead) -> String {
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("read header");
            assert!(!line.is_empty(), "server closed the connection");
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length:") {
                length = value.trim().parse().expect("content length");
            }
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).expect("read body");
        String::from_utf8(body).expect("utf-8 body")
    }

    let mut child = morrow()
        .arg("lsp")
        .current_dir(repo_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start language server");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#,
    );
    let initialized = receive(&mut stdout);
    assert!(
        initialized.contains("semanticTokensProvider"),
        "{initialized}"
    );
    assert!(initialized.contains("inlayHintProvider"), "{initialized}");

    let source = "fn main() {\n    let name = \"Ada\"\n    name.\n}\n";
    send(
        &mut stdin,
        &format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"file:///lsp-test.morrow","languageId":"morrow","version":1,"text":"{}"}}}}}}"#,
            escape(source)
        ),
    );
    let diagnostics = receive(&mut stdout);
    assert!(diagnostics.contains("publishDiagnostics"), "{diagnostics}");
    assert!(diagnostics.contains("P0002"), "{diagnostics}");

    send(
        &mut stdin,
        &format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"file:///lsp-test.morrow"}},"position":{{"line":2,"character":9}}}}}}"#
        ),
    );
    let completion = receive(&mut stdout);
    assert!(completion.contains("\"trim\""), "{completion}");
    assert!(completion.contains("\"toUpper\""), "{completion}");

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/documentSymbol","params":{"textDocument":{"uri":"file:///lsp-test.morrow"}}}"#,
    );
    let symbols = receive(&mut stdout);
    assert!(symbols.contains("\"main\""), "{symbols}");

    send(
        &mut stdin,
        r#"{"jsonrpc":"2.0","id":4,"method":"shutdown","params":null}"#,
    );
    let _ = receive(&mut stdout);
    send(&mut stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#);
    let status = child.wait().expect("server exit");
    assert!(status.success(), "language server exited with {status}");
    let mut errors = String::new();
    child
        .stderr
        .take()
        .expect("stderr")
        .read_to_string(&mut errors)
        .expect("read stderr");
    assert!(errors.is_empty(), "{errors}");
}

#[test]
fn shipped_raylib_native_package_contains_compiled_morrow_helpers() {
    let repository = repo_root();
    let directory = temp_project();
    let archive = directory.join("raylib.mpk");
    let packaged = run(&[
        "package",
        repository.join("libraries/raylib").to_str().unwrap(),
        "-o",
        archive.to_str().unwrap(),
    ]);
    assert!(packaged.status.success(), "{}", stderr(&packaged));
    let inspected = run(&["inspect", archive.to_str().unwrap(), "--list", "--verify"]);
    assert!(inspected.status.success(), "{}", stderr(&inspected));
    let entries = stdout(&inspected);
    assert!(entries.contains("kind: native-library"), "{entries}");
    assert!(entries.contains("bytecode/lib.mbc"), "{entries}");
    assert!(entries.contains("headers/raylib.h"), "{entries}");
    assert!(entries.contains("headers/raylib.mh"), "{entries}");
    assert!(
        entries.contains("native/linux-x86_64/libraylib.so.6.2.0"),
        "{entries}"
    );
    assert!(
        entries.contains("native/windows-x86_64/raylib.dll"),
        "{entries}"
    );
    let reader = morrow_package::PackageReader::open(&archive).unwrap();
    let metadata = String::from_utf8(reader.read("metadata/package.toml").unwrap()).unwrap();
    assert!(
        metadata.contains("bytecode = \"bytecode/lib.mbc\""),
        "{metadata}"
    );
    let module = reader
        .read_bytecode("bytecode/lib.mbc")
        .expect("raylib helper bytecode decodes");
    for helper in [
        "rectangle",
        "vector2",
        "color",
        "camera2D",
        "SetTraceLogLevel",
        "DrawTexturePro",
    ] {
        assert!(
            module
                .program
                .items
                .iter()
                .any(|item| item.name() == Some(helper)),
            "raylib helper module is missing `{helper}`"
        );
    }
    let _ = std::fs::remove_dir_all(directory);
}
