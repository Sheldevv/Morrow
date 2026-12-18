//! Fused runtime integration tests against the real `morrowvm` binary.
//! These cover the host side of `morrow build --fused --target TARGET`:
//! payload execution, arguments, embedded assets, corruption handling,
//! bytecode compatibility and stripping before fusion.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use morrow_bytecode::{fuse, Asset, BytecodeModule, Module, FUSED_FOOTER_LEN, FUSED_MAGIC};
use morrow_semantics::check;
use morrow_syntax::parse_program;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const IDLE_MARKER: &[u8; 16] = b"MORROW-FUSE-IDLE";
const HOST_MARKER: &[u8; 16] = b"MORROW-FUSE-HOST";

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-vm-fused-{label}-{}-{index}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("temp directory");
    directory
}

fn payload(source: &str, assets: Vec<Asset>) -> Vec<u8> {
    let parsed = parse_program(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "parse diagnostics: {:?}",
        parsed.diagnostics
    );
    let checked = check(&parsed.program);
    assert!(
        checked.diagnostics.is_empty(),
        "check diagnostics: {:?}",
        checked.diagnostics
    );
    let module = Module::new(
        "fused-test.morrow",
        source.len(),
        parsed.program,
        checked.types,
        checked.conversions,
        assets,
    );
    morrow_bytecode::encode(&module).expect("encode image")
}

fn replace_markers(image: &mut [u8]) {
    let mut start = 0;
    while start + IDLE_MARKER.len() <= image.len() {
        if &image[start..start + IDLE_MARKER.len()] == IDLE_MARKER {
            image[start..start + IDLE_MARKER.len()].copy_from_slice(HOST_MARKER);
            start += IDLE_MARKER.len();
        } else {
            start += 1;
        }
    }
}

fn write_executable(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("write fused executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

fn host_runtime_image() -> Vec<u8> {
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_morrowvm")).expect("read morrowvm binary");
    assert!(
        bytes
            .windows(IDLE_MARKER.len())
            .any(|window| window == IDLE_MARKER),
        "morrowvm must contain the fused host marker"
    );
    bytes
}

fn fuse_with_runtime(path: &Path, payload: &[u8], strip_host: bool) {
    let mut image = host_runtime_image();
    if strip_host {
        if let Some(stripped) = strip_image(&image) {
            image = stripped;
        }
    }
    replace_markers(&mut image);
    let fused = fuse(&image, payload);
    write_executable(path, &fused);
}

fn strip_image(image: &[u8]) -> Option<Vec<u8>> {
    let directory = temp_dir("strip");
    let source = directory.join("runtime");
    let stripped = directory.join("stripped");
    std::fs::write(&source, image).ok()?;
    let status = Command::new("strip")
        .arg("-o")
        .arg(&stripped)
        .arg(&source)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    let result = if status.success() {
        std::fs::read(&stripped).ok()
    } else {
        None
    };
    let _ = std::fs::remove_dir_all(directory);
    result.filter(|bytes| {
        bytes
            .windows(IDLE_MARKER.len())
            .any(|window| window == IDLE_MARKER)
    })
}

fn run(path: &Path, args: &[&str]) -> Output {
    Command::new(path)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("run {}: {error}", path.display()))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn fused_vm_runs_payload_with_arguments_and_assets() {
    let directory = temp_dir("run");
    let executable = directory.join("app");
    let image = payload(
        "fn main(args: Args, assets: Assets) throws IOError {\n    print(\"argc {args.len()}\")\n    let text = assets.readText(\"config/app.txt\")?\n    print(text.trim())\n    print(assets.exists(\"missing.txt\"))\n}\n",
        vec![Asset {
            name: "config/app.txt".into(),
            bytes: b"asset from fused vm\n".to_vec(),
        }],
    );
    fuse_with_runtime(&executable, &image, false);
    let output = run(&executable, &["one", "two"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "argc 2\nasset from fused vm\nfalse\n");

    // The payload is intact and has the expected format version.
    let bytes = std::fs::read(&executable).unwrap();
    let embedded = morrow_bytecode::embedded_payload(&bytes).expect("embedded payload");
    let decoded = morrow_bytecode::decode(embedded).expect("decode payload");
    assert_eq!(decoded.format_major, morrow_bytecode::FORMAT_MAJOR);
    assert_eq!(decoded.format_minor, morrow_bytecode::FORMAT_MINOR);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn fused_vm_rejects_malformed_truncated_and_incompatible_payloads() {
    let directory = temp_dir("integrity");
    let image = payload("fn main() {\n    print(\"ok\")\n}\n", Vec::new());

    // Corrupt payload bytes: footer magic remains, checksum fails.
    let corrupt_path = directory.join("corrupt");
    let mut host = host_runtime_image();
    replace_markers(&mut host);
    let mut fused = fuse(&host, &image);
    let payload_end = fused.len() - FUSED_FOOTER_LEN;
    fused[payload_end - 1] ^= 0xff;
    write_executable(&corrupt_path, &fused);
    let failed = run(&corrupt_path, &[]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(stderr(&failed).contains("corrupt"), "{}", stderr(&failed));

    // Truncated footer: magic is damaged, but the marked host reports loss.
    let truncated_path = directory.join("truncated");
    let mut truncated = fused.clone();
    truncated.truncate(truncated.len() - 4);
    write_executable(&truncated_path, &truncated);
    let failed = run(&truncated_path, &[]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        stderr(&failed).contains("no Morrow payload") || stderr(&failed).contains("corrupt"),
        "{}",
        stderr(&failed)
    );
    assert!(!stdout(&failed).contains("usage"));

    // A marked host whose payload was removed reports the loss and does not
    // print the VM usage text.
    let lost_path = directory.join("lost");
    let mut lost = host_runtime_image();
    replace_markers(&mut lost);
    write_executable(&lost_path, &lost);
    let failed = run(&lost_path, &[]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        stderr(&failed).contains("no Morrow payload"),
        "{}",
        stderr(&failed)
    );

    // A valid footer around a newer bytecode major version fails version
    // compatibility cleanly.
    let future_path = directory.join("future");
    let mut future_payload = image.clone();
    future_payload[8] = 2;
    let mut future_host = host_runtime_image();
    replace_markers(&mut future_host);
    write_executable(&future_path, &fuse(&future_host, &future_payload));
    let failed = run(&future_path, &[]);
    assert_eq!(failed.status.code(), Some(1));
    assert!(
        stderr(&failed).contains("not supported") || stderr(&failed).contains("incompatible"),
        "{}",
        stderr(&failed)
    );

    // The footer magic constant is part of the documented format.
    assert_eq!(FUSED_MAGIC, *b"MORROW-FUSED-1\0\0");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn normal_vm_mode_and_future_modules_still_work() {
    let directory = temp_dir("normal");
    let image = payload("fn main() {\n    print(\"normal mode\")\n}\n", Vec::new());
    let image_path = directory.join("app.mbc");
    std::fs::write(&image_path, &image).unwrap();
    let output = run(
        Path::new(env!("CARGO_BIN_EXE_morrowvm")),
        &[image_path.to_str().unwrap()],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "normal mode\n");
    let version = run(Path::new(env!("CARGO_BIN_EXE_morrowvm")), &["--version"]);
    assert!(version.status.success());
    assert!(stdout(&version).contains("morrowvm"));

    // Bytecode modules embedded in an image work through a fused host too.
    let helper_source = "pub fn value() -> Int = 41\n";
    let helper_parsed = parse_program(helper_source);
    let helper_checked = check(&helper_parsed.program);
    let helper = Module::new(
        "helper.morrow",
        helper_source.len(),
        helper_parsed.program,
        helper_checked.types,
        helper_checked.conversions,
        Vec::new(),
    );
    let helper_types = helper
        .types
        .iter()
        .map(|(offset, ty)| (*offset as usize, ty.clone()))
        .collect();
    let helper_conversions = helper
        .conversions
        .iter()
        .map(|((start, end), ty)| ((*start as usize, *end as usize), ty.clone()))
        .collect();
    let main_source = "fn main() {\n    print(42)\n}\n";
    let parsed = parse_program(main_source);
    let checked = check(&parsed.program);
    let main_module = Module::new(
        "main.morrow",
        main_source.len(),
        parsed.program,
        checked.types,
        checked.conversions,
        Vec::new(),
    )
    .with_modules(vec![BytecodeModule::new(
        vec!["helper".into()],
        helper.program,
        helper_types,
        helper_conversions,
    )]);
    let with_modules = morrow_bytecode::encode(&main_module).unwrap();
    let fused_path = directory.join("modules");
    fuse_with_runtime(&fused_path, &with_modules, false);
    let output = run(&fused_path, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "42\n");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn host_stripping_before_payload_is_supported_and_late_stripping_is_safe() {
    let directory = temp_dir("strip");
    let executable = directory.join("app");
    let image = payload("fn main() {\n    print(\"still runs\")\n}\n", Vec::new());
    fuse_with_runtime(&executable, &image, true);
    let output = run(&executable, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "still runs\n");

    // Running `strip` after fusion may discard trailing bytes. If it does, the
    // marked runtime must report the lost payload; if the tool keeps trailing
    // data, the application still runs. It must never print VM usage or a
    // different program.
    if Command::new("strip").arg("--version").output().is_ok() {
        let late = directory.join("late-strip");
        std::fs::copy(&executable, &late).unwrap();
        let stripped = Command::new("strip")
            .arg("--strip-all")
            .arg(&late)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if stripped.is_ok() {
            let output = run(&late, &[]);
            if output.status.success() {
                assert_eq!(stdout(&output), "still runs\n");
            } else {
                assert_eq!(output.status.code(), Some(1));
                assert!(
                    stderr(&output).contains("no Morrow payload")
                        || stderr(&output).contains("corrupt"),
                    "{}",
                    stderr(&output)
                );
                assert!(!stdout(&output).contains("usage"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(directory);
}
