//! End-to-end tests for user generic functions and generic methods:
//! interpreter, bytecode VM, standalone VM, fused and native refusal,
//! inference from calls, closures, variadic arguments and expected types,
//! explicit type arguments, project modules and diagnostics.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-generics-{}-{label}-{index}",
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

fn assert_models_match(directory: &Path, file: &Path, expected: &str) {
    let path = file.to_str().unwrap();
    let interpreter = morrow(directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    assert_eq!(stdout(&interpreter), expected);

    let temporary_vm = morrow(directory, &["run", "--bytecode", path]);
    assert!(
        temporary_vm.status.success(),
        "stderr: {}",
        stderr(&temporary_vm)
    );
    assert_eq!(stdout(&temporary_vm), expected);

    let image = directory.join("generics.mbc");
    let build = morrow(
        directory,
        &["build", "--bytecode", path, "-o", image.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let standalone = morrow(directory, &["vm", image.to_str().unwrap()]);
    assert!(
        standalone.status.success(),
        "stderr: {}",
        stderr(&standalone)
    );
    assert_eq!(stdout(&standalone), expected);

    let fused = directory.join("generics-fused");
    let build = morrow(
        directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, directory);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), expected);
}

const SOURCE: &str = r#"enum Color { Red, Blue }

type Holder = { values: List<Int> }

extend Holder {
    fn replaceWith<T>(self: view Holder, value: T) -> (List<Int>, T) {
        return (self.values, value)
    }
}

fn identity<T>(value: T) -> T pure {
    return value
}

fn apply<A, B>(value: A, f: fn(A) -> B) -> B {
    return f(value)
}

fn firstOr<T>(items: List<T>, fallback: T) -> T {
    return items.first().unwrapOr(fallback)
}

fn emptyOf<T>() -> List<T> {
    return List<T>.new()
}

fn pair<A, B>(left: A, right: B) -> (A, B) {
    return (left, right)
}

fn collect<A, B>(items: List<A>, f: fn(A) -> B) -> List<B> {
    return items.map(f)
}

fn foldWith<T, U>(items: List<T>, initial: U, combine: fn(U, T) -> U) -> U {
    return items.fold(initial, combine)
}

fn same<T>(left: T, right: T) -> Bool {
    return left == right
}

fn countDown<T>(value: T, count: Int) -> T {
    if count <= 0 { return value }
    return countDown<T>(value, count - 1)
}

fn pickFirst<T>(fallback: T, items: T...) -> T {
    if items.isEmpty() { return fallback }
    return items.first().unwrapOr(fallback)
}

fn someOf<T>(value: T) -> Option<T> {
    return .Some(value)
}

fn lookup<T>(items: List<T>, index: Int) -> T? {
    return items.get(index)
}

fn main() {
    print(identity(42))
    print(identity("hi"))
    print(identity<Text>("explicit"))
    print(identity<List<Int>>([1, 2]))
    print(apply(5, |x| x * 2))
    print(apply("ab", |s| "{s}!"))
    print(apply<Int, Text>(7, |x| "{x}!"))
    print(firstOr([1, 2], 0))
    print(firstOr(List<Text>.new(), "none"))
    let typed: List<Int> = emptyOf()
    print(typed)
    let nested: List<List<Text>> = emptyOf()
    print(nested)
    let (a, b) = pair<Int, List<Text>>(1, ["x", "y"])
    print(a)
    print(b)
    let (c, d) = pair([1], Color.Blue)
    print(c)
    print(d)
    let h = Holder { values: [1, 2] }
    let (v, t) = h.replaceWith("done")
    print(v)
    print(t)
    let (mv, mt) = h.replaceWith<Text>("method")
    print(mv)
    print(mt)
    print(same(1, 1))
    print(same("a", "b"))
    print(same([1, 2], [1, 2]))
    print(same(List<Int>.new(), List<Int>.new()))
    print(countDown("x", 3))
    let box = Holder { values: [9] }
    print(countDown(box, 1).values)
    print(collect([1, 2, 3], |x| "{x}"))
    print(foldWith([1, 2, 3], 10, |acc, item| acc + item))
    print(someOf(5).unwrapOr(0))
    print(lookup(["a", "b"], 1).unwrapOr("?"))
    print(lookup(["a", "b"], 9).isNone())
    print(pickFirst(0, 4, 5))
    print(pickFirst("x", ...["a", "b"]))
    print(pickFirst(7))
}
"#;

const EXPECTED: &str = "42
hi
explicit
[1, 2]
10
ab!
7!
1
none
[]
[]
1
[x, y]
[1]
Color.Blue
[1, 2]
done
[1, 2]
method
true
false
true
true
x
[9]
[1, 2, 3]
16
5
b
true
4
a
7
";

#[test]
fn generic_functions_and_methods_match_across_interpreter_vm_and_fused() {
    let (directory, file) = source_file("models", SOURCE);
    assert_models_match(&directory, &file, EXPECTED);
}

#[test]
fn generic_module_functions_work_inferred_and_explicit_across_models() {
    let root = temp_dir("project");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("morrow.toml"),
        "[package]\nname = \"realm\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[language]\noop_mode = \"project\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/tools.morrow"),
        r#"package realm.tools

pub fn identity<T>(value: T) -> T { return value }
pub fn pair<A, B>(left: A, right: B) -> (A, B) { return (left, right) }
pub fn emptyOf<T>() -> List<T> { return List<T>.new() }
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.morrow"),
        r#"package realm

import realm.tools as tools

fn main() {
    print(tools.identity(3))
    print(tools.identity<Text>("explicit"))
    let values: List<Int> = tools.emptyOf()
    print(values)
    let (a, b) = tools.pair(1, "two")
    print(a)
    print(b)
}
"#,
    )
    .unwrap();
    let expected = "3\nexplicit\n[]\n1\ntwo\n";
    let main = root.join("src/main.morrow");
    let path = main.to_str().unwrap();

    let interpreter = morrow(&root, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    assert_eq!(stdout(&interpreter), expected);

    let temporary_vm = morrow(&root, &["run", "--bytecode", path]);
    assert!(
        temporary_vm.status.success(),
        "stderr: {}",
        stderr(&temporary_vm)
    );
    assert_eq!(stdout(&temporary_vm), expected);

    let image = root.join("module.mbc");
    let build = morrow(
        &root,
        &["build", "--bytecode", path, "-o", image.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let standalone = morrow(&root, &["vm", image.to_str().unwrap()]);
    assert!(
        standalone.status.success(),
        "stderr: {}",
        stderr(&standalone)
    );
    assert_eq!(stdout(&standalone), expected);

    let fused = root.join("module-fused");
    let build = morrow(
        &root,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, &root);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), expected);
}

#[test]
fn generic_functions_report_inference_argument_and_purity_errors() {
    for (source, code) in [
        (
            "fn same<T>(a: T, b: T) -> T { return a }\nfn main() { print(same(1, \"x\")) }\n",
            "T030",
        ),
        (
            "fn make<T>() -> T { panic(\"no\") }\nfn main() { let x = make() }\n",
            "T033",
        ),
        (
            "fn id<T>(x: T) -> T { return x }\nfn main() { print(id<Int, Text>(1)) }\n",
            "T008",
        ),
        (
            "fn plain(x: Int) -> Int { return x }\nfn main() { print(plain<Int>(1)) }\n",
            "T011",
        ),
        (
            "fn id<T>(x: T) -> T { return x }\nfn main() { let f = id }\n",
            "T092",
        ),
        (
            "fn double<T>(x: T) -> T { return x + x }\nfn main() { print(double(2)) }\n",
            "T030",
        ),
        (
            "fn empty<T>() -> List<T> { return List<T>.new() }\nfn main() { let x: List<Int> = empty(1) }\n",
            "T031",
        ),
        (
            "fn pick<T>(fallback: T, items: T...) -> T { return fallback }\nfn main() { print(pick(0, \"x\")) }\n",
            "T030",
        ),
        (
            "fn impure<T>(x: T) -> T { print(x); return x }\nfn callPure() -> Int pure { return impure(1) }\nfn main() { print(callPure()) }\n",
            "E010",
        ),
        (
            "type H = { v: Int }\nextend H { fn f<T>(self: view H, x: T) -> T { return x } }\nfn main() { let h = H { v: 1 }; print(h.f<Int, Text>(1)) }\n",
            "T008",
        ),
        (
            "type H = { v: Int }\nextend H { fn f(self: view H) -> Int { return self.v } }\nfn main() { let h = H { v: 1 }; print(h.f<Int>()) }\n",
            "T011",
        ),
        (
            "type H = { v: Int }\nextend H { fn f<T>(self: view H, x: T) -> T { return x } }\nfn main() { let h = H { v: 1 }; print(h.f<Text>(1)) }\n",
            "T030",
        ),
        (
            "type H = { v: Int }\nextend H { fn f<T>(self: view H) -> T { panic(\"no\") } }\nfn main() { let h = H { v: 1 }; print(h.f()) }\n",
            "T033",
        ),
    ] {
        let (directory, file) = source_file("diagnostics", source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()]);
        assert!(!output.status.success(), "{source}: expected {code}");
        assert!(
            stderr(&output).contains(&format!("error[{code}]")),
            "{source}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn native_backend_lowers_generic_functions_methods_and_calls() {
    for source in [
        "fn identity<T>(x: T) -> T { return x }\nfn main() { print(identity(1)) }\n",
        "fn identity<T>(x: T) -> T { return x }\nfn main() { print(identity<Int>(1)) }\n",
        "type H = { v: Int }\nextend H { fn f<T>(self: view H, x: T) -> T { return x } }\nfn main() { let h = H { v: 1 }; print(h.f<Int>(1)) }\n",
        "fn pair<A, B>(a: A, b: B) -> (A, B) { return (a, b) }\nfn main() { let p = pair(1, 2) }\n",
    ] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("generics-native");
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
