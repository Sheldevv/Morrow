//! End-to-end tests for the collection ecosystem, TextBuilder, text
//! encodings, Unicode-aware text indexing and core combinators: interpreter,
//! bytecode VM, standalone VM, fused and native refusal, purity, mutation,
//! JSON round trips, diagnostics and runtime limits.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-stdlib-{}-{label}-{index}",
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

    let image = directory.join("stdlib.mbc");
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

    let fused = directory.join("stdlib-fused");
    let build = morrow(
        directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let fused_run = run_direct(&fused, directory);
    assert!(fused_run.status.success(), "stderr: {}", stderr(&fused_run));
    assert_eq!(stdout(&fused_run), expected);
}

const COLLECTION_SOURCE: &str = r#"enum Priority { Low, High }

type Task = { name: Text, priority: Priority, tags: List<Text> }

fn sumQueue(q: Queue<Int>) -> Int {
    var total = 0
    for value in q {
        total += value
    }
    return total
}

fn sumStack(s: Stack<Int>) -> Int {
    var total = 0
    for value in s {
        total += value
    }
    return total
}

fn addToQueue(q: mut Queue<Int>, value: Int) {
    q.enqueue(value)
}

fn main() {
    var emptyQ: Queue<Int> = Queue.new()
    print(emptyQ)
    print(emptyQ.len())
    print(emptyQ.isEmpty())
    print(emptyQ.front())
    print(emptyQ.dequeue())
    var q = Queue.of(1, 2, 3)
    print(q)
    print(q.front())
    print(q.back())
    print(q.contains(2))
    print(q.contains(9))
    print(q.values())
    print(sumQueue(q))
    addToQueue(q, 4)
    print(q)
    print(q.dequeue())
    print(q.dequeue())
    print(q)
    print(q == Queue.of(3, 4))
    print(q == Queue.of(4, 3))
    let qCopy = q
    q.enqueue(5)
    print(qCopy)
    var qClone = q.clone()
    qClone.enqueue(6)
    print(q)
    print(qClone)
    q.clear()
    print(q.isEmpty())
    print(q.len())
    print(q.dequeue())
    let explicitNew = Queue<Int>.new()
    let explicitOf = Queue<Text>.of("x", "y")
    print(explicitNew)
    print(explicitOf)

    var emptyS: Stack<Text> = Stack.new()
    print(emptyS)
    print(emptyS.peek())
    print(emptyS.pop())
    var s = Stack.of(1, 2)
    s.push(3)
    print(s)
    print(s.peek())
    print(s.values())
    print(sumStack(s))
    print(s.contains(2))
    print(s.contains(9))
    print(s.pop())
    print(s.pop())
    print(s.len())
    print(s.pop())
    print(s.pop())
    s.clear()
    print(s.isEmpty())
    print(Stack.of(1, 2) == Stack.of(1, 2))
    print(Stack.of(1, 2) == Stack.of(2, 1))

    var emptyD: Deque<Int> = Deque.new()
    print(emptyD)
    print(emptyD.front())
    print(emptyD.back())
    print(emptyD.popFront())
    print(emptyD.popBack())
    var d = Deque.of(2, 3)
    d.pushFront(1)
    d.pushBack(4)
    print(d)
    print(d.front())
    print(d.back())
    print(d.values())
    print(d.contains(3))
    print(d.contains(9))
    var dSum = 0
    for value in d {
        dSum += value
    }
    print(dSum)
    print(d.popFront())
    print(d.popBack())
    print(d)
    print(d.len())
    d.clear()
    print(d.isEmpty())
    print(Deque.of(1, 2, 3) == Deque.of(1, 2, 3))
    print(Deque.of(1, 2, 3) == Deque.of(3, 2, 1))
    var explicitDeque = Deque<Int>.of(7, 8)
    print(explicitDeque)
    let copyDeque = explicitDeque
    explicitDeque.pushBack(9)
    print(copyDeque)
    print(explicitDeque)

    var nestedQ: Queue<List<Int>> = Queue.of([1, 2], [3])
    print(nestedQ)
    nestedQ.enqueue([4, 5])
    print(nestedQ.len())
    print(nestedQ.values())
    var stackMap: Map<Text, Stack<Int>> = map { "a": Stack.of(1, 2) }
    print(stackMap)
    print(stackMap.mapValues(|stack| stack.len()))
    print(Stack.of(1, 2) == stackMap.getOrElse("a", Stack.of()))

    print([1, 2, 3, 4, 5].chunked(2))
    print([1, 2, 3].chunked(5))
    print(List<Int>.new().chunked(2))
    print([1, 2, 3].take(0))
    print([1, 2, 3].take(2))
    print([1, 2, 3].take(9))
    print([1, 2, 3].drop(0))
    print([1, 2, 3].drop(2))
    print([1, 2, 3].drop(9))
    print([1, 2].flatMap(|value| [value, value * 10]))
    print([1, 2].flatMap(|value| List<Int>.new()))
    print([3, 1, 3, 2].toSet())
    print([1, 2].toQueue())
    print([1, 2].toStack())
    print([1, 2].toDeque())
    print([1, 2].toSet() == Set.of(2, 1))
    print([1, 2].toQueue() == Queue.of(1, 2))
    print([1, 2].toStack() == Stack.of(1, 2))
    print([1, 2].toDeque() == Deque.of(1, 2))

    let m: Map<Text, Int> = map { "a": 1, "b": 2 }
    print(m.getOrElse("a", 0))
    print(m.getOrElse("z", 9))
    let merged = m.merge(map { "b": 20, "c": 3 })
    print(merged)
    print(m)
    print(merged.len())
    print(m.mapValues(|value| value * 10))
    print(m.mapValues(|value| "{value}!"))

    let a = Set.of(1, 2)
    let b = Set.of(2, 3)
    let emptySet: Set<Int> = Set.new()
    print(emptySet.isSubsetOf(a))
    print(a.isSubsetOf(Set.of(1, 2, 3)))
    print(a.isSubsetOf(b))
    print(Set.of(1, 2, 3).isSupersetOf(a))
    print(a.isSupersetOf(b))
    print(a.symmetricDifference(b))
    print(a.symmetricDifference(a))
    print(emptySet.symmetricDifference(a))

    let task = Task { name: "ship", priority: Priority.High, tags: ["a", "b"] }
    let tasks = Queue.of(task)
    print(tasks)
    print(tasks.contains(Task { name: "ship", priority: Priority.High, tags: ["a", "b"] }))
    let tasksEncoded = Json.encode(tasks).unwrapOr("[]")
    print(tasksEncoded)
    print(Json.decode<Queue<Task>>(tasksEncoded))
    let queueEncoded = Json.encode(Queue.of([1, 2], [3])).unwrapOr("[]")
    print(queueEncoded)
    print(Json.decode<Queue<List<Int>>>(queueEncoded))
    let stackEncoded = Json.encode(Stack.of(1, 2)).unwrapOr("[]")
    print(stackEncoded)
    print(Json.decode<Stack<Int>>(stackEncoded))
    let dequeDecoded = Json.decode<Deque<Int>>("[1, 2, 3]")
    print(dequeDecoded)
    let mapDecoded = Json.decode<Map<Text, Queue<Int>>>("\{ \"a\": [1, 2] \}")
    print(mapDecoded)
    print(Json.decode<Queue<Int>>("[1, \"x\"]").isErr())
    print(Json.decode<Stack<Int>>("5").isErr())
}
"#;

const COLLECTION_EXPECTED: &str = "Queue[]
0
true
Option.None
Option.None
Queue[1, 2, 3]
Some(1)
Some(3)
true
false
[1, 2, 3]
6
Queue[1, 2, 3]
Some(1)
Some(2)
Queue[3]
false
false
Queue[3]
Queue[3, 5]
Queue[3, 5, 6]
true
0
Option.None
Queue[]
Queue[x, y]
Stack[]
Option.None
Option.None
Stack[1, 2, 3]
Some(3)
[1, 2, 3]
6
true
false
Some(3)
Some(2)
1
Some(1)
Option.None
true
true
false
Deque[]
Option.None
Option.None
Option.None
Option.None
Deque[1, 2, 3, 4]
Some(1)
Some(4)
[1, 2, 3, 4]
true
false
10
Some(1)
Some(4)
Deque[2, 3]
2
true
true
false
Deque[7, 8]
Deque[7, 8]
Deque[7, 8, 9]
Queue[[1, 2], [3]]
3
[[1, 2], [3], [4, 5]]
{a: Stack[1, 2]}
{a: 2}
true
[[1, 2], [3, 4], [5]]
[[1, 2, 3]]
[]
[]
[1, 2]
[1, 2, 3]
[1, 2, 3]
[3]
[]
[1, 10, 2, 20]
[]
{3, 1, 2}
Queue[1, 2]
Stack[1, 2]
Deque[1, 2]
true
true
true
true
1
9
{a: 1, b: 20, c: 3}
{a: 1, b: 2}
3
{a: 10, b: 20}
{a: 1!, b: 2!}
true
true
false
true
false
{1, 3}
{}
{1, 2}
Queue[Task { name: ship, priority: Priority.High, tags: [a, b] }]
true
[{\"name\":\"ship\",\"priority\":{\"tag\":\"High\"},\"tags\":[\"a\",\"b\"]}]
Ok(Queue[Task { name: ship, priority: Priority.High, tags: [a, b] }])
[[1,2],[3]]
Ok(Queue[[1, 2], [3]])
[1,2]
Ok(Stack[1, 2])
Ok(Deque[1, 2, 3])
Ok({a: Queue[1, 2]})
true
true
";

const TEXT_SOURCE: &str = r#"fn pureHello() -> Text pure {
    var b = TextBuilder.new()
    b.append("hi")
    return b.build()
}

fn appendTwice(b: mut TextBuilder, text: Text) {
    b.append(text)
    b.append(text)
}

fn main() {
    var b = TextBuilder.new()
    print("[{b.build()}]")
    print(b.isEmpty())
    b.append("hello")
    b.appendChar(' ')
    b.appendLine("world")
    b.append("hé😀")
    print(b.len())
    print(b.build())
    var snap = b.build()
    b.append("tail")
    print(snap)
    print(b.build())
    appendTwice(b, "!")
    print(b.build())
    b.clear()
    print(b.len())
    print(b.isEmpty())
    print("[{b.build()}]")
    let tb: TextBuilder = TextBuilder.new()
    print(tb.len())
    print(pureHello())

    let text = "héllo😀"
    print(text.len())
    print(text.charAt(0))
    print(text.charAt(1))
    print(text.charAt(5))
    print(text.charAt(6))
    print(text.charAt(-1))
    print(text.codePointAt(1))
    print(text.codePointAt(5))
    print(text.codePointAt(6))
    print(text.slice(1, 3))
    print(text.slice(0, 0))
    print(text.slice(0, 6))
    print(text.slice(2, 1))
    print(text.slice(-1, 2))
    print(text.slice(0, 7))
    print(text.indexOf("l"))
    print(text.lastIndexOf("l"))
    print(text.indexOf("é"))
    print(text.indexOf("z"))
    print(text.indexOf(""))
    print(text.lastIndexOf(""))

    print(std.text.charAt("hé", 1))
    print(std.text.charAt("hé", 9))
    print(std.text.codePoints("hé😀"))
    print(std.text.fromCodePoints([104, 233, 128512]))
    print(std.text.fromCodePoints([]).unwrapOr("bad"))
    print(std.text.fromCodePoints([-1]).isErr())
    print(std.text.fromCodePoints([55296]).isErr())
    print(std.text.fromCodePoints([1114112]).isErr())

    print(std.text.encodeHex(""))
    print(std.text.encodeHex("hé😀"))
    print(std.text.decodeHex("68C3A9"))
    print(std.text.decodeHex(""))
    print(std.text.decodeHex("68 c3").isErr())
    print(std.text.decodeHex("abc").isErr())
    print(std.text.decodeHex("zz").isErr())
    print(std.text.decodeHex("ff").isErr())
    match std.text.decodeHex("abc") {
        .Ok(decoded) => print(decoded)
        .Err(ParseError.Invalid(message)) => print(message)
    }

    print(std.text.encodeBase64(""))
    print(std.text.encodeBase64("f"))
    print(std.text.encodeBase64("fo"))
    print(std.text.encodeBase64("foo"))
    print(std.text.encodeBase64("foobar"))
    print(std.text.encodeBase64("hé😀"))
    let encoded = std.text.encodeBase64("hé😀")
    print(std.text.decodeBase64(encoded))
    print(std.text.decodeBase64("").unwrapOr("bad"))
    print(std.text.decodeBase64("Zg").isErr())
    print(std.text.decodeBase64("Zg===").isErr())
    print(std.text.decodeBase64("Zg=").isErr())
    print(std.text.decodeBase64("====").isErr())
    print(std.text.decodeBase64("Zh==").isErr())
    print(std.text.decodeBase64("Zm9=").isErr())
    print(std.text.decodeBase64("Z===").isErr())
    print(std.text.decodeBase64("Zg=A").isErr())
    print(std.text.decodeBase64("Zm9vYmFy\n").isErr())
    print(std.text.decodeBase64("/w==").isErr())
    match std.text.decodeBase64("/w==") {
        .Ok(decoded) => print(decoded)
        .Err(ParseError.Invalid(message)) => print(message)
    }
}
"#;

const TEXT_EXPECTED: &str = "[]\ntrue\n15\nhello world\nhé😀\nhello world\nhé😀\nhello world\nhé😀tail\nhello world\nhé😀tail\n0\ntrue\n[]\n0\nhi\n6\nSome(h)\nSome(é)\nSome(😀)\nOption.None\nOption.None\nSome(233)\nSome(128512)\nOption.None\nSome(él)\nSome()\nSome(héllo😀)\nOption.None\nOption.None\nOption.None\nSome(2)\nSome(3)\nSome(1)\nOption.None\nSome(0)\nSome(6)\nSome(é)\nOption.None\n[104, 233, 128512]\nOk(hé😀)\n\ntrue\ntrue\ntrue\n\n68c3a9f09f9880\nOk(hé)\nOk()\ntrue\ntrue\ntrue\ntrue\nhex text must have an even number of digits, found 3\n\nZg==\nZm8=\nZm9v\nZm9vYmFy\naMOp8J+YgA==\nOk(hé😀)\n\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\nbase64 data is not valid UTF-8\n";

const CORE_SOURCE: &str = r#"enum CoreError { Bad, Worse }
enum OtherError { Failed }

fn main() {
    let some: Option<Int> = .Some(5)
    let none: Option<Int> = .None
    print(some.orElse(none))
    print(none.orElse(some))
    print(some.orElse(some).unwrapOr(0))
    print(some.unwrapOrElse(|| { print("called-some"); 0 }))
    print(none.unwrapOrElse(|| { print("called-none"); 9 }))

    let ok: Result<Int, CoreError> = .Ok(12)
    let err: Result<Int, CoreError> = .Err(CoreError.Worse)
    print(ok.ok())
    print(err.ok())
    print(ok.err())
    print(err.err())
    print(ok.unwrapOrElse(|_e| { print("called-ok"); 0 }))
    print(err.unwrapOrElse(|e| match e {
        .Bad => 1,
        .Worse => 2,
    }))
    print(err.unwrapOrElse(|e| { print("{e}"); 7 }))
    let mapped = err.mapErr(|_e| OtherError.Failed)
    print(mapped.isErr())
    print(mapped.err())
    print(ok.mapErr(|_e| OtherError.Failed).unwrapOr(0))
    print(ok.mapErr(|_e| OtherError.Failed).isOk())

    print((0..5).len())
    print((0..=5).len())
    print((5..5).len())
    print((5..=5).len())
    print((5..1).len())
    print((1..=0).len())
    print((-3..2).len())
    var rangeSum = 0
    for value in (1..4) {
        rangeSum += value
    }
    print(rangeSum)
}
"#;

const CORE_EXPECTED: &str = "Some(5)\nSome(5)\n5\n5\ncalled-none\n9\nSome(12)\nOption.None\nOption.None\nSome(CoreError.Worse)\n12\n2\nCoreError.Worse\n7\ntrue\nSome(OtherError.Failed)\n12\ntrue\n5\n6\n0\n1\n0\n0\n5\n6\n";

#[test]
fn collection_ecosystem_matches_across_models() {
    let (directory, file) = source_file("collections", COLLECTION_SOURCE);
    assert_models_match(&directory, &file, COLLECTION_EXPECTED);
}

#[test]
fn text_builder_encodings_and_unicode_match_across_models() {
    let (directory, file) = source_file("text", TEXT_SOURCE);
    assert_models_match(&directory, &file, TEXT_EXPECTED);
}

#[test]
fn core_combinators_and_range_len_match_across_models() {
    let (directory, file) = source_file("core", CORE_SOURCE);
    assert_models_match(&directory, &file, CORE_EXPECTED);
}

#[test]
fn new_collections_text_and_core_report_type_mutation_and_arity_errors() {
    for (source, code) in [
        (
            "fn main() { let q = Queue.new() }\n",
            "T033",
        ),
        (
            "fn main() { let q: Queue<Int> = Queue.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { let q = Queue.of(1, \"x\") }\n",
            "T030",
        ),
        (
            "fn main() { let q = Queue.of(1); q.enqueue(2) }\n",
            "M020",
        ),
        (
            "fn main() { var q = Queue.of(1); for mut x in q { print(x) } }\n",
            "T034",
        ),
        (
            "fn main() { var q = Queue.of(1); q.enqueue(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { var s = Stack.of(1); s.push(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { var d = Deque.of(1); d.pushFront(\"x\") }\n",
            "T030",
        ),
        (
            "fn main() { print(Queue.of(1).map(|x| x)) }\n",
            "T032",
        ),
        (
            "fn main() { print([1].toQueue(2)) }\n",
            "T031",
        ),
        (
            "fn main() { let b = TextBuilder.new(); b.append(\"x\") }\n",
            "M020",
        ),
        (
            "fn main() { let b = TextBuilder.new(1) }\n",
            "T031",
        ),
        (
            "fn main() { var b = TextBuilder.new(); b.append(1) }\n",
            "T030",
        ),
        (
            "fn main() { let b = TextBuilder<Int>.new() }\n",
            "T011",
        ),
        (
            "fn main() { print(std.text.encodeHex(1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.encodeHex(\"a\", \"b\")) }\n",
            "T031",
        ),
        (
            "fn main() { print(std.text.decodeHex(1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.fromCodePoints([\"x\"])) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.fromCodePoints(1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(\"x\".charAt(\"a\")) }\n",
            "T030",
        ),
        (
            "fn main() { print(\"x\".slice(1)) }\n",
            "T031",
        ),
        (
            "fn main() { print(\"x\".charAt<Int>(0)) }\n",
            "T011",
        ),
        (
            "fn main() { print([1].flatMap(|x| x)) }\n",
            "T030",
        ),
        (
            "fn main() { print([1].chunked(\"x\")) }\n",
            "T030",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; print(m.mapValues(|a, b| a)) }\n",
            "T031",
        ),
        (
            "fn main() { print(Set.of(1).isSubsetOf(Set.of(\"x\"))) }\n",
            "T030",
        ),
        (
            "fn main() { let o: Option<Int> = .None; print(o.orElse(1)) }\n",
            "T030",
        ),
        (
            "fn main() { let o: Option<Int> = .None; print(o.unwrapOrElse(|x| x)) }\n",
            "T031",
        ),
        (
            "fn main() { let o: Option<Int> = .None; print(o.unwrapOrElse(1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.decodeHex(\"0\").mapErr(|e| 1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.text.decodeHex(\"0\").unwrapOrElse(|e| 1)) }\n",
            "T030",
        ),
        (
            "fn main() { print((0..5).len(1)) }\n",
            "T031",
        ),
        (
            "fn add(q: Queue<Int>) { q.enqueue(1) }\nfn main() { var q = Queue.of(1); add(q) }\n",
            "M020",
        ),
        (
            "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; print(m.merge(1)) }\n",
            "T030",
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
fn list_chunk_and_slice_sizes_report_runtime_errors() {
    for (source, message) in [
        (
            "fn main() { print([1, 2].chunked(0)) }\n",
            "List.chunked size must be positive",
        ),
        (
            "fn main() { print([1, 2].take(-1)) }\n",
            "List.take count must be non-negative",
        ),
        (
            "fn main() { print([1, 2].drop(-1)) }\n",
            "List.drop count must be non-negative",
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

#[test]
fn native_backend_lowers_new_collections_text_and_core_features() {
    for source in [
        "fn main() { let q = Queue.of(1, 2); print(q) }\n",
        "fn main() { var q: Queue<Int> = Queue.new(); q.enqueue(1) }\n",
        "fn main() { var s: Stack<Int> = Stack.new(); s.push(1) }\n",
        "fn main() { let d = Deque.of(1, 2); print(d.len()) }\n",
        "fn main() { let b = TextBuilder.new(); print(b.len()) }\n",
        "fn main() { print([1, 2].toQueue()) }\n",
        "fn main() { print([1, 2].toStack()) }\n",
        "fn main() { print([1, 2].toDeque()) }\n",
        "fn main() { let m: Map<Text, Int> = map { \"a\": 1 }; print(m.merge(map { \"b\": 2 })) }\n",
        "fn main() { let s = Set.of(1); print(s.isSubsetOf(Set.of(1, 2))) }\n",
        "fn main() { print(std.text.encodeHex(\"hi\")) }\n",
        "fn main() { print(std.text.decodeBase64(\"YQ==\")) }\n",
        "fn main() { print(std.text.codePoints(\"a\")) }\n",
        "fn main() { print(\"abc\".charAt(0)) }\n",
        "fn main() { let o: Option<Int> = .None; print(o.orElse(.Some(1))) }\n",
        "fn main() { let r: Result<Int, ParseError> = .Ok(1); print(r.ok()) }\n",
        "fn main() { print((0..5).len()) }\n",
    ] {
        let (directory, file) = source_file("native", source);
        let native = directory.join("stdlib-native");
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
#[test]
fn native_supported_milestone_helpers_match_the_interpreter() {
    let source = r#"fn main() {
    print([1, 2, 3].chunked(2))
    print([1, 2].flatMap(|x| [x, x * 10]))
    print("abc".slice(0, 1))
}
"#;
    let (directory, file) = source_file("native-milestone-positive", source);
    let path = file.to_str().unwrap();
    let interpreter = morrow(&directory, &["run", path]);
    assert!(
        interpreter.status.success(),
        "stderr: {}",
        stderr(&interpreter)
    );
    let native = directory.join("milestone-native-ok");
    let build = morrow(&directory, &["build", path, "-o", native.to_str().unwrap()]);
    assert!(build.status.success(), "stderr: {}", stderr(&build));
    let executed = run_direct(&native, &directory);
    assert!(executed.status.success(), "stderr: {}", stderr(&executed));
    assert_eq!(stdout(&executed), stdout(&interpreter));
    assert_eq!(
        stdout(&executed),
        "[[1, 2], [3]]\n[1, 10, 2, 20]\nSome(a)\n"
    );
}
