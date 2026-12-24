//! End-to-end tests for the eager `List` collection utilities: interpreter,
//! bytecode VM, standalone VM, fused and native refusal, purity, generic
//! behavior, diagnostics, invalid indices and iteration mutation rules.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-collections-{}-{label}-{index}",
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

    let image = directory.join("collections.mbc");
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

    let fused = directory.join("collections-fused");
    let build = morrow(
        directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, directory);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), expected);
}

const SOURCE: &str = r#"fn firstAt(values: view List<Int>, needle: Int) -> Int? pure {
    return values.indexOf(needle)
}

fn lastAt(values: view List<Int>, needle: Int) -> Int? pure {
    return values.lastIndexOf(needle)
}

fn reversedCopy(names: view List<Text>) -> List<Text> pure {
    return names.reversed()
}

type Point = { x: Int, y: Int }

fn main() {
    var values = [3, 1, 4, 1, 5]
    print(values.len())
    print(values.isEmpty())
    print(values.first().unwrapOr(0))
    print(values.last().unwrapOr(0))
    print(values.contains(4))
    print(values.contains(9))
    print(values.indexOf(1).unwrapOr(-1))
    print(values.lastIndexOf(1).unwrapOr(-1))
    print(values.indexOf(9).isNone())
    print(values.lastIndexOf(9).isNone())
    print(firstAt(values, 4).unwrapOr(-1))
    print(lastAt(values, 9).isNone())

    let copy = values.reversed()
    print(copy)
    print(values)
    print(values.reversed().len())

    print(values.removeAt(2).unwrapOr(0))
    print(values)
    print(values.removeAt(-1).isNone())
    print(values.removeAt(4).isNone())
    print(values)
    var empty: List<Int> = List.new()
    print(empty.first().isNone())
    print(empty.last().isNone())
    print(empty.isEmpty())
    print(empty.removeAt(0).isNone())
    print(empty.remove(1))
    print(empty.contains(1))
    print(empty.indexOf(1).isNone())
    print(empty.lastIndexOf(1).isNone())
    print(empty.reversed().isEmpty())

    values.insert(0, 7)
    values.insert(2, 8)
    values.insert(values.len(), 9)
    print(values)
    print(values.len())
    print(values.remove(1))
    print(values)
    print(values.remove(1))
    print(values.remove(1))
    print(values)

    let names = ["Ada", "Grace", "Linus"]
    print(reversedCopy(names))
    print(names)

    let points: List<Point> = [
        Point { x: 1, y: 2 },
        Point { x: 3, y: 4 },
        Point { x: 1, y: 2 }
    ]
    let target = Point { x: 1, y: 2 }
    let other = Point { x: 3, y: 4 }
    print(points.indexOf(target).unwrapOr(-1))
    print(points.lastIndexOf(target).unwrapOr(-1))
    print(points.contains(other))
    let rows: List<List<Int>> = [[1, 2], [3], [1, 2]]
    print(rows.indexOf([1, 2]).unwrapOr(-1))
    print(rows.lastIndexOf([1, 2]).unwrapOr(-1))

    let fixed: Int[3] = [1, 2, 3]
    print(fixed.len())
    print(fixed.isEmpty())

    values.clear()
    print(values)
    print(values.isEmpty())
}
"#;

const EXPECTED: &str = "5\nfalse\n3\n5\ntrue\nfalse\n1\n3\ntrue\ntrue\n2\ntrue\n[5, 1, 4, 1, 3]\n[3, 1, 4, 1, 5]\n5\n4\n[3, 1, 1, 5]\ntrue\ntrue\n[3, 1, 1, 5]\ntrue\ntrue\ntrue\ntrue\nfalse\nfalse\ntrue\ntrue\ntrue\n[7, 3, 8, 1, 1, 5, 9]\n7\ntrue\n[7, 3, 8, 1, 5, 9]\ntrue\nfalse\n[7, 3, 8, 5, 9]\n[Linus, Grace, Ada]\n[Ada, Grace, Linus]\n0\n2\ntrue\n0\n2\n3\nfalse\n[]\ntrue\n";

const HIGHER_ORDER_SOURCE: &str = r#"fn hasLarge(values: view List<Int>) -> Bool pure {
    return values.any(|value| value > 5)
}

fn allPositive(values: view List<Int>) -> Bool pure {
    return values.all(|value| value > 0)
}

fn sum(values: view List<Int>) -> Int pure {
    return values.fold(0, |acc, value| acc + value)
}

type Task = {
    title: Text,
    done: Bool
}

fn main() {
    let values = [1, 2, 3, 4, 5]
    print(values.any(|value| { print("any {value}"); value == 3 }))
    print(values.any(|value| { print("never {value}"); value > 9 }))
    print(values.all(|value| { print("all {value}"); value < 4 }))
    print(values.all(|value| { print("allok {value}"); value > 0 }))
    print(values.find(|value| { print("find {value}"); value % 2 == 0 }).unwrapOr(-1))
    print(values.findIndex(|value| { print("findIndex {value}"); value > 3 }).unwrapOr(-1))
    print(values.count(|value| { print("count {value}"); value % 2 == 1 }))
    values.forEach(|value| print("each {value}"))
    print(hasLarge(values))
    print(allPositive(values))
    print(sum(values))
    print(values.fold("", |acc, value| "{acc}[{value}]"))
    print(values.reduce(|left, right| left + right).unwrapOr(0))
    print(values.reduce(|left, right| { print("reduce {left} {right}"); left * right }).unwrapOr(0))

    let single = [7]
    print(single.reduce(|left, right| { print("single combine"); left + right }).unwrapOr(0))
    let words = ["a", "bb", "ccc"]
    print(words.reduce(|left, right| "{left}+{right}").unwrapOr("none"))

    var empty: List<Int> = List.new()
    print(empty.any(|value| { print("empty any"); true }))
    print(empty.all(|value| { print("empty all"); false }))
    print(empty.find(|value| { print("empty find"); true }).isNone())
    print(empty.findIndex(|value| { print("empty findIndex"); true }).isNone())
    print(empty.count(|value| { print("empty count"); true }))
    empty.forEach(|value| print("empty each"))
    print(empty.fold(10, |acc, value| acc + value))
    print(empty.reduce(|left, right| left + right).isNone())

    let tasks: List<Task> = [
        Task { title: "write", done: true },
        Task { title: "test", done: false },
        Task { title: "ship", done: true }
    ]
    print(tasks.count(|task| task.done))
    print(tasks.find(|task| !task.done).unwrapOr(Task { title: "none", done: false }).title)
    print(tasks.any(|task| task.title == "ship"))
    print(tasks.all(|task| task.title != ""))

    var numbers = [1, 2]
    numbers.add(3)
    numbers.add(4)
    print(numbers)
    print(numbers.pop().unwrapOr(0))
    print(numbers)
}
"#;

const HIGHER_ORDER_EXPECTED: &str = r#"any 1
any 2
any 3
true
never 1
never 2
never 3
never 4
never 5
false
all 1
all 2
all 3
all 4
false
allok 1
allok 2
allok 3
allok 4
allok 5
true
find 1
find 2
2
findIndex 1
findIndex 2
findIndex 3
findIndex 4
3
count 1
count 2
count 3
count 4
count 5
3
each 1
each 2
each 3
each 4
each 5
false
true
15
[1][2][3][4][5]
15
reduce 1 2
reduce 2 3
reduce 6 4
reduce 24 5
120
7
a+bb+ccc
false
true
true
true
0
10
true
2
test
true
true
[1, 2, 3, 4]
4
[1, 2, 3]
"#;

const SET_MAP_SOURCE: &str = r#"type Point = { x: Int, y: Int }

fn containsThree(values: view Set<Int>) -> Bool pure {
    return values.contains(3)
}

fn firstValue(values: view Set<Int>) -> Int pure {
    return values.values().first().unwrapOr(-1)
}

fn main() {
    var seen: Set<Int> = Set.new()
    print(seen.isEmpty())
    print(seen.len())
    print(seen.insert(3))
    print(seen.insert(1))
    print(seen.insert(3))
    print(seen)
    print(seen.values())
    print(seen.contains(1))
    print(seen.contains(9))
    print(seen.remove(1))
    print(seen.remove(1))
    print(seen)
    seen.insert(2)
    print(seen.sorted())
    print(containsThree(seen))
    print(firstValue(seen))
    let copy = seen
    let inserted = seen.insert(4)
    print(inserted)
    print(seen)
    print(copy)

    let built: Set<Int> = Set.of(3, 1, 3, 2)
    print(built)
    print(built.values())
    print(built.len())
    let other: Set<Int> = Set.of(2, 3, 5)
    print(built.union(other))
    print(built.intersection(other))
    print(built.difference(other))
    print(built == Set.of(1, 2, 3))
    print(built == Set.of(2, 1, 3))
    print(built == Set.of(1, 2))
    print(Set.of(1, 2, 2) == Set.of(2, 1))
    for item in Set.of(3, 1, 2) {
        print("set item {item}")
    }

    let points: Set<Point> = Set.of(
        Point { x: 1, y: 2 },
        Point { x: 1, y: 2 },
        Point { x: 3, y: 4 }
    )
    print(points.len())
    print(points.contains(Point { x: 3, y: 4 }))
    print(points.contains(Point { x: 9, y: 9 }))
    let nested: Set<List<Int>> = Set.of([1, 2], [1, 2], [3])
    print(nested.len())
    print(nested.contains([3]))

    var emptySet: Set<Int> = Set.new()
    print(emptySet.isEmpty())
    print(emptySet.len())
    print(emptySet.values().isEmpty())
    print(emptySet.sorted().isEmpty())
    print(emptySet.contains(1))
    print(emptySet.remove(1))
    print(emptySet.union(Set.of(1, 2)))
    print(emptySet.intersection(Set.of(1, 2)))
    print(emptySet.difference(Set.of(1, 2)))
    emptySet.clear()
    print(emptySet.isEmpty())

    var scores: Map<Text, Int> = map { "Ada": 10, "Grace": 20 }
    print(scores.containsValue(20))
    print(scores.containsValue(30))
    print(scores.containsValue(10))
    scores.insert("Grace", 30)
    print(scores.containsValue(20))
    print(scores.containsValue(30))
    print(scores.get("Grace").unwrapOr(0))
    var emptyMap: Map<Text, Int> = Map.new()
    print(emptyMap.containsValue(1))
    print(emptyMap.isEmpty())
    emptyMap.clear()
    print(emptyMap.isEmpty())
    scores.clear()
    print(scores.isEmpty())
    print(scores.len())
    print(scores.values().isEmpty())

    let explicitList: List<Int> = List<Int>.new()
    print(explicitList.isEmpty())
    let explicitStrings: List<Text> = List<Text>.of("a", "b")
    print(explicitStrings)
    let explicitMap: Map<Text, Int> = Map<Text, Int>.new()
    print(explicitMap.isEmpty())
    var explicitSet: Set<Int> = Set<Int>.new()
    print(explicitSet.insert(5))
    print(explicitSet.insert(5))
    print(explicitSet)
    let explicitOf: Set<Int> = Set<Int>.of(2, 2, 3)
    print(explicitOf)

    let encoded = Json.encode(Set.of(3, 1, 3)).unwrapOr("")
    print(encoded)
    let decoded = Json.decode<Set<Int>>("[1, 2, 2, 3]").unwrapOr(Set.of(9))
    print(decoded.sorted())
    print(Json.decode<Set<Int>>("\"text\"").isErr())
}
"#;

const SET_MAP_EXPECTED: &str = r#"true
0
true
true
false
{3, 1}
[3, 1]
true
false
true
false
{3}
[2, 3]
true
3
true
{3, 2, 4}
{3, 2}
{3, 1, 2}
[3, 1, 2]
3
{3, 1, 2, 5}
{3, 2}
{1}
true
true
false
true
set item 3
set item 1
set item 2
2
true
false
2
true
true
0
true
true
false
false
{1, 2}
{}
{}
true
true
false
true
false
true
30
false
true
true
true
0
true
true
[a, b]
true
true
false
{5}
{2, 3}
[3,1]
[1, 2, 3]
true
"#;

#[test]
fn collection_helpers_match_across_interpreter_vm_and_fused() {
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

    let image = directory.join("collections.mbc");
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

    let fused = directory.join("collections-fused");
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
fn higher_order_list_helpers_match_across_models_with_short_circuit() {
    let (directory, file) = source_file("higher-order", HIGHER_ORDER_SOURCE);
    assert_models_match(&directory, &file, HIGHER_ORDER_EXPECTED);
}

#[test]
fn set_map_and_json_semantics_match_across_models() {
    let (directory, file) = source_file("set-map", SET_MAP_SOURCE);
    assert_models_match(&directory, &file, SET_MAP_EXPECTED);
}

#[test]
fn native_backend_lowers_new_list_helpers() {
    for source in [
        "fn main() { var m: Map<Text, Int> = Map.new(); m.clear() }\n",
        "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; let has = m.containsValue(1) }\n",
        "fn main() { let s: Set<Int> = Set.new() }\n",
        "fn main() { let s: Set<Int> = Set.of(1, 2); let has = s.contains(1) }\n",
        "fn main() { var s: Set<Int> = Set.of(1); let inserted = s.insert(2) }\n",
        "fn main() { var s: Set<Int> = Set.of(1, 2); let removed = s.remove(1) }\n",
        "fn main() { let s: Set<Int> = Set.of(1, 2); let u = s.union(Set.of(2, 3)) }\n",
        "fn main() { let s: Set<Int> = Set<Int>.new() }\n",
    ] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("collections-native");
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
fn native_supported_list_helpers_match_the_interpreter() {
    let source = r#"fn main() {
    let xs = [3, 1, 2]
    print(xs.indexOf(1))
    print(xs.lastIndexOf(2))
    print(xs.first() ?? 0)
    print(xs.last() ?? 0)
    print(xs.reversed())
    var ys = [1, 2]
    ys.insert(0, 3)
    print(ys)
    print(ys.removeAt(0) ?? 0)
    print(ys.remove(2))
    print(xs.any(|x| x > 2))
    print(xs.all(|x| x > 0))
    print(xs.find(|x| x > 1) ?? 0)
    print(xs.findIndex(|x| x > 1) ?? -1)
    print(xs.count(|x| x > 1))
    print(xs.fold(0, |a, b| a + b))
    print(xs.reduce(|a, b| a + b) ?? 0)
    print(xs.sorted())
    print(xs.take(2))
    print(xs.drop(1))
    print(xs.join(","))
    let names = ["a", "b"]
    print(names.indexOf("b"))
    var zs: List<Int> = []
    zs.add(7)
    zs.forEach(|x| print(x))
    xs.map(|x| x * 2).filter(|x| x > 2).forEach(|x| print(x))
    print([1, 2, 3].chunked(2))
    print([1, 2].flatMap(|x| [x, x * 10]))
}
"#;
    let (directory, file) = source_file("native-list-positive", source);
    let path = file.to_str().unwrap();
    let interpreter = morrow(&directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    let native = directory.join("collections-native-ok");
    let build = morrow(&directory, &["build", path, "-o", native.to_str().unwrap()]);
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let executed = run_direct(&native, &directory);
    assert!(executed.status.success(), "stderr: {}", stderr(&executed));
    assert_eq!(stdout(&executed), stdout(&interpreter));
    assert_eq!(
        stdout(&executed),
        "Some(1)\nSome(2)\n3\n2\n[2, 1, 3]\n[3, 1, 2]\n3\ntrue\ntrue\ntrue\n3\n0\n2\n6\n6\n[1, 2, 3]\n[3, 1]\n[1, 2]\n3,1,2\nSome(1)\n7\n6\n4\n[[1, 2], [3]]\n[1, 10, 2, 20]\n"
    );
}

#[test]
fn collection_helpers_report_type_mutation_and_iteration_errors() {
    for (source, code) in [
        (
            "fn main() { let xs = [1]; let found = xs.indexOf() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.indexOf(1, 2) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.indexOf(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.lastIndexOf() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.lastIndexOf(\"x\") }\n",
            "T030",
        ),
        ("fn main() { let xs = [1]; xs.contains() }\n", "T031"),
        ("fn main() { let xs = [1]; xs.contains(\"x\") }\n", "T030"),
        (
            "fn main() { let xs = [1]; let value = xs.first(1) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let value = xs.last(1) }\n",
            "T031",
        ),
        ("fn main() { let xs = [1]; xs.reversed(1) }\n", "T031"),
        (
            "fn main() { let xs = [1]; let value = xs.removeAt() }\n",
            "T031",
        ),
        (
            "fn main() { var xs = [1]; let value = xs.removeAt(\"0\") }\n",
            "T030",
        ),
        (
            "fn main() { var xs = [1]; let value = xs.removeAt(0, 1) }\n",
            "T031",
        ),
        ("fn main() { var xs = [1]; xs.insert(0) }\n", "T031"),
        ("fn main() { var xs = [1]; xs.insert(\"0\", 1) }\n", "T030"),
        ("fn main() { var xs = [1]; xs.insert(0, \"x\") }\n", "T030"),
        ("fn main() { var xs = [1]; xs.insert(0, 1, 2) }\n", "T031"),
        ("fn main() { var xs = [1]; xs.remove() }\n", "T031"),
        ("fn main() { var xs = [1]; xs.remove(\"x\") }\n", "T030"),
        ("fn main() { let xs = [1]; xs.insert(0, 2) }\n", "M020"),
        (
            "fn main() { let xs = [1]; let value = xs.removeAt(0) }\n",
            "M020",
        ),
        (
            "fn main() { let xs = [1]; let removed = xs.remove(1) }\n",
            "M020",
        ),
        ("fn main() { let xs = [1]; xs.clear() }\n", "M020"),
        (
            "fn main() { var xs = [1, 2]; for mut x in xs { xs.insert(0, x) } }\n",
            "M030",
        ),
        (
            "fn main() { var xs = [1, 2]; for mut x in xs { let removed = xs.removeAt(0) } }\n",
            "M030",
        ),
        (
            "fn main() { var xs = [1, 2]; for mut x in xs { let removed = xs.remove(x) } }\n",
            "M030",
        ),
        (
            "fn main() { var xs = [1, 2]; for mut x in xs { xs.clear() } }\n",
            "M030",
        ),
        (
            "fn main() { let xs: Int[2] = [1, 2]; let found = xs.indexOf(1) }\n",
            "T032",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any(|x| true, 1) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any(1) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any(|x, y| true) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.any(|x: Text| true) }\n",
            "T030",
        ),
        (
            "enum Err { Bad }\nfn bad(x: Int) -> Bool throws Err { return true }\nfn main() { let xs = [1]; let has = xs.any(bad) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.all() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let has = xs.all(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.find() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.find(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.findIndex(1) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let found = xs.findIndex(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let n = xs.count() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let n = xs.count(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; xs.forEach() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; xs.forEach(1) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; xs.forEach(|x| x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.fold() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.fold(0) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.fold(0, 1) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.fold(0, |acc, x| acc + true) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.fold(\"\", |acc, x| acc + x) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.reduce() }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.reduce(|a, b| a + b, 1) }\n",
            "T031",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.reduce(1) }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.reduce(|a, b| \"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; let result = xs.reduce(|a| a) }\n",
            "T031",
        ),
        (
            "fn main() { let xs: Int[2] = [1, 2]; let has = xs.any(|x| true) }\n",
            "T032",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; let has = m.containsValue() }\n",
            "T031",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; let has = m.containsValue(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; let has = m.containsValue(1, 2) }\n",
            "T031",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; m.clear(1) }\n",
            "T031",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; m.clear() }\n",
            "M020",
        ),
        (
            "fn main() { let s = Set.new() }\n",
            "T033",
        ),
        (
            "fn main() { let s: Set = Set.new() }\n",
            "T008",
        ),
        (
            "fn main() { let s: Set<Int, Text> = Set.new() }\n",
            "T008",
        ),
        (
            "fn main() { let s: Set<Int> = Set.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1, \"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let has = s.contains() }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let has = s.contains(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); let inserted = s.insert(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); let inserted = s.insert() }\n",
            "T031",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); let removed = s.remove(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); let removed = s.remove() }\n",
            "T031",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); s.clear(1) }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let v = s.values(1) }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let u = s.union() }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let u = s.union(1) }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let u = s.union(Set.of(\"x\")) }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let i = s.intersection(Set.of(\"x\")) }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let d = s.difference(1) }\n",
            "T030",
        ),
        (
            "type Point = { x: Int, y: Int }\nfn main() { let s: Set<Point> = Set.of(Point { x: 1, y: 2 }); let sorted = s.sorted() }\n",
            "T030",
        ),
        (
            "fn main() { var s: Set<Int> = Set.of(1); let x = s.add(2) }\n",
            "T032",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let x = s[0] }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let inserted = s.insert(2) }\n",
            "M020",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); let removed = s.remove(1) }\n",
            "M020",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); s.clear() }\n",
            "M020",
        ),
        (
            "fn main() { let s: Set<Int> = Set.of(1); for mut x in s { } }\n",
            "T034",
        ),
        (
            "fn main() { var xs = [1]; xs.add() }\n",
            "T031",
        ),
        (
            "fn main() { var xs = [1]; xs.add(1, 2) }\n",
            "T031",
        ),
        (
            "fn main() { var xs = [1]; xs.add(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let xs = [1]; xs.add(2) }\n",
            "M020",
        ),
        (
            "fn main() { let xs: Int[2] = [1, 2]; xs.add(3) }\n",
            "T032",
        ),
        (
            "fn main() { let xs: List<Int> = List<Int, Text>.new() }\n",
            "T008",
        ),
        (
            "fn main() { let xs: List<Int> = List<Int>.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { let m: Map<Text, Int> = Map<Text>.new() }\n",
            "T008",
        ),
        (
            "fn main() { let m: Map<Text, Int> = Map<Text, Int>.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set<Int, Text>.new() }\n",
            "T008",
        ),
        (
            "fn main() { let s: Set<Int> = Set<Int>.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { let s: Set<Int> = Set<Int, Text>.of(1) }\n",
            "T008",
        ),
        (
            "fn main() { let xs: List<Int> = List<Int>.of(1, \"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let s: Set<Int> = Set<Int>.of(1, \"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let xs: List<Int> = List<Text>.of(\"a\") }\n",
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
}

#[test]
fn insert_rejects_invalid_indices_without_clamping() {
    for (source, message) in [
        (
            "fn main() { var xs = [1, 2]; xs.insert(-1, 3) }\n",
            "List.insert index -1 is out of bounds for length 2",
        ),
        (
            "fn main() { var xs = [1, 2]; xs.insert(3, 3) }\n",
            "List.insert index 3 is out of bounds for length 2",
        ),
        (
            "fn main() { var xs: List<Int> = List.new(); xs.insert(1, 3) }\n",
            "List.insert index 1 is out of bounds for length 0",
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
