//! End-to-end tests for `std.math`: deterministic math, random and noise
//! helpers across the interpreter, bytecode VM, standalone VM, fused and native
//! execution models, purity checks and runtime errors.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-math-{}-{label}-{index}",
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

const FULL_SOURCE: &str = r#"use std.math

fn pureDistance(x: Float, y: Float) -> Float pure {
    return sqrt(x * x + y * y)
}

fn main() {
    print(PI)
    print(TAU)
    print(E)
    print(sqrt(9.0))
    print(cbrt(27.0))
    print(pow(2.0, 10.0))
    print(exp(0.0))
    print(ln(1.0))
    print(log2(8.0))
    print(log10(100.0))
    print(sin(0.0))
    print(cos(0.0))
    print(tan(0.0))
    print(asin(0.0))
    print(acos(1.0))
    print(atan(0.0))
    print(atan2(0.0, 1.0))
    print(sinh(0.0))
    print(cosh(0.0))
    print(tanh(0.0))
    print(floor(-1.25))
    print(ceil(1.25))
    print(round(-1.5))
    print(trunc(-1.75))
    print(hypot(3.0, 4.0))
    print(sign(-2.5))
    print(lerp(10.0, 20.0, 0.25))
    print(inverseLerp(10.0, 20.0, 15.0))
    print(remap(5.0, 0.0, 10.0, 100.0, 200.0))
    print(smoothstep(0.0, 10.0, 5.0))
    print(degrees(PI))
    print(radians(180.0))
    print(isNaN(0.0 / 0.0))
    print(isInfinite(1.0 / 0.0))
    print(abs(-7))
    print(abs(-2.5))
    print(min(3, 8))
    print(max(3.5, 8.5))
    print(clamp(12, 0, 10))
    print(gcd(48, 18))
    print(lcm(6, 8))
    print(isPrime(97))
    print(isPrime(98))
    print(factorial(5))
    print(pureDistance(3.0, 4.0))
    seed(42)
    let a = random()
    let b = randomRange(10.0, 20.0)
    let c = randomInt(1, 6)
    let d = randomBool()
    let e = randomGaussian()
    print(a)
    print(b)
    print(c)
    print(d)
    print(e)
    seed(42)
    print(random() == a)
    print(randomRange(10.0, 20.0) == b)
    print(randomInt(1, 6) == c)
    print(randomBool() == d)
    print(randomGaussian() == e)
    print(noise(1.25))
    print(noise2(1.25, 2.5))
    print(perlin(1.25))
    print(perlin2(1.25, 2.5))
    print(fbm(1.25, 2.5, 4))
    print(fbm(1.25, 2.5))
    print(fbm1(1.25, 3))
    print(std.math.sqrt(16.0))
    print(std.math.PI)
    let noiseBefore = noise(0.5)
    seed(7)
    let first = random()
    seed(7)
    print(random() == first)
    print(noise(0.5) == noiseBefore)
}
"#;

const FULL_EXPECTED: &str = "3.141592653589793\n6.283185307179586\n2.718281828459045\n3.0\n3.0\n1024.0\n1.0\n0.0\n3.0\n2.0\n0.0\n1.0\n0.0\n0.0\n0.0\n0.0\n0.0\n0.0\n1.0\n0.0\n-2.0\n2.0\n-2.0\n-1.0\n5.0\n-1.0\n12.5\n0.5\n150.0\n0.5\n180.0\n3.141592653589793\ntrue\ntrue\n7\n2.5\n3\n8.5\n10\n6\n24\ntrue\nfalse\n120\n5.0\n0.7415648787718233\n11.599103928769201\n1\nfalse\n0.1883526341159315\ntrue\ntrue\ntrue\ntrue\ntrue\n0.8167379456514748\n0.2606170064918244\n-0.146484375\n0.4968525406923398\n0.3725709749706127\n0.3725709749706127\n0.7614963784904818\n4.0\n3.141592653589793\ntrue\ntrue\n";

fn run_direct(executable: &Path, cwd: &Path) -> Output {
    let home = cwd.join(".home");
    Command::new(executable)
        .current_dir(cwd)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .output()
        .unwrap_or_else(|error| panic!("{}: {error}", executable.display()))
}

#[test]
fn math_helpers_match_across_execution_models() {
    let (directory, file) = source_file("models", FULL_SOURCE);
    let path = file.to_str().unwrap();

    let interpreter = morrow(&directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    assert_eq!(stdout(&interpreter), FULL_EXPECTED);

    let temporary_vm = morrow(&directory, &["run", "--bytecode", path]);
    assert!(
        temporary_vm.status.success(),
        "stderr: {}",
        stderr(&temporary_vm)
    );
    assert_eq!(stdout(&temporary_vm), FULL_EXPECTED);

    let image = directory.join("math.mbc");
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
    assert_eq!(stdout(&standalone), FULL_EXPECTED);

    let native = directory.join("math-native");
    let build = morrow(&directory, &["build", path, "-o", native.to_str().unwrap()]);
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let native_run = run_direct(&native, &directory);
    assert!(
        native_run.status.success(),
        "stderr: {}",
        stderr(&native_run)
    );
    assert_eq!(stdout(&native_run), FULL_EXPECTED);

    let fused = directory.join("math-fused");
    let build = morrow(
        &directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, &directory);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), FULL_EXPECTED);
}

#[test]
fn pure_functions_allow_math_but_reject_random_state() {
    let source =
        "fn dist() -> Float pure { return sqrt(16.0) + abs(-2.5) }\nfn main() { print(dist()) }\n";
    let (directory, file) = source_file("pure-ok", source);
    let output = morrow(&directory, &["check", file.to_str().unwrap()]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    for statement in [
        "seed(1)",
        "let value = random()",
        "let value = randomRange(0.0, 1.0)",
        "let value = randomInt(1, 2)",
        "let value = randomBool()",
        "let value = randomNormal(0.0, 1.0)",
        "let value = randomGaussian()",
    ] {
        let source = format!("fn bad() pure {{ {statement} }}\nfn main() {{}}\n");
        let (directory, file) = source_file("pure-random", &source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()]);
        assert!(!output.status.success(), "{statement}: expected E010");
        assert!(
            stderr(&output).contains("error[E010]"),
            "{statement}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn math_reports_type_arity_and_runtime_errors() {
    for (source, code) in [
        ("fn main() { print(sqrt(4)) }\n", "T030"),
        ("fn main() { print(sin()) }\n", "T031"),
        ("fn main() { print(min(1, 2.0)) }\n", "T030"),
        ("fn main() { print(abs(\"x\")) }\n", "T030"),
        ("fn main() { print(std.math.nope(1.0)) }\n", "T011"),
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
        ("fn main() { print(factorial(21)) }\n", "factorial"),
        ("fn main() { print(fbm(1.0, 2.0, 0)) }\n", "octaves"),
        ("fn main() { print(randomInt(5, 1)) }\n", "randomInt"),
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
