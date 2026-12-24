//! End-to-end tests for Number, transparent aliases, class declaration
//! styles, struct representation attributes and capitalization-free concise
//! type disambiguation.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_root(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!(
        "morrow-lang-{}-{label}-{index}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn source_file(label: &str, source: &str) -> (PathBuf, PathBuf) {
    let root = temp_root(label);
    let file = root.join("main.morrow");
    write(&file, source);
    (root, file)
}

fn morrow(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_morrow"))
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", cwd.join(".morrow-home"))
        .env("HOME", cwd.join(".morrow-home"))
        .env_remove("MORROW_REGISTRY")
        .env_remove("MORROW_REGISTRY_URL")
        .env_remove("MORROW_TOKEN")
        .output()
        .unwrap_or_else(|error| panic!("morrow {args:?}: {error}"))
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "command failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn failed(output: &Output) -> String {
    assert!(
        !output.status.success(),
        "command unexpectedly succeeded: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    )
}

const NUMBER_PROGRAM: &str = r#"
fn calculate(a: Number, b: Number) -> Number {
    return a + b
}

fn main() {
    let x: Int = 10
    let y: Double = 2.5
    let result: Number = calculate(x, y)
    print(result)

    let ten: Number = 10
    let two: Number = 2
    print(ten / two)
    print(ten + 2.5)
    print(7 / 2)
    print(calculate(1, 2))
    print(result as Int)
    print(ten as Double)
    print(calculate(1, 2) == 3)
    print(calculate(1, 2.5) == 3.5)

    let mixed = [1, 2.5]
    print(mixed[0])
    print(mixed[1])

    var values: List<Number> = List.new()
    values.push(1)
    values.push(2.5)
    var sum: Number = 0
    for value in values {
        sum += value
    }
    print(sum)

    let scores: {Text: Number} = map { "a": 1, "b": 2.5 }
    print(scores["a"] ?? 0)
    print(scores["b"] ?? 0)

    let maybe: Number? = .Some(4)
    print(maybe ?? 0.0)

    let choice: Number = if true { 1 } else { 2.5 }
    print(choice)

    let decoded = Json.decode<Number>("42")
    let fromJson = match decoded {
        .Ok(value) => value,
        .Err(_) => 0
    }
    print(fromJson)
}
"#;

const NUMBER_OUTPUT: &str =
    "12.5\n5\n12.5\n3\n3\n12\n10.0\ntrue\ntrue\n1\n2.5\n3.5\n1\n2.5\n4\n1\n42\n";

#[test]
fn number_interoperates_in_strict_mode_and_preserves_representation() {
    let (root, file) = source_file("number", NUMBER_PROGRAM);
    let output = ok(&morrow(&root, &["run", file.to_str().unwrap()]));
    assert_eq!(output, NUMBER_OUTPUT);
}

#[test]
fn number_is_not_dynamic_or_lenient() {
    let root = temp_root("number-strict");
    let file = root.join("main.morrow");
    write(
        &file,
        "fn main() {\n    let raw = 1 + 2.5\n    print(raw)\n}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T030"), "{text}");

    write(
        &file,
        "fn main() {\n    let value: Number = 2.5\n    let narrow: Int = value\n    print(narrow)\n}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T030"), "{text}");
}

#[test]
fn number_runs_in_vm_fused_and_native() {
    let (root, file) = source_file("number-models", NUMBER_PROGRAM);
    let interpreter = ok(&morrow(&root, &["run", file.to_str().unwrap()]));
    assert_eq!(interpreter, NUMBER_OUTPUT);

    let image = root.join("number.mbc");
    ok(&morrow(
        &root,
        &[
            "build",
            "--bytecode",
            file.to_str().unwrap(),
            "-o",
            image.to_str().unwrap(),
        ],
    ));
    assert_eq!(
        ok(&morrow(&root, &["vm", image.to_str().unwrap()])),
        NUMBER_OUTPUT
    );

    let fused = root.join("number-fused");
    ok(&morrow(
        &root,
        &[
            "build",
            "--fused",
            file.to_str().unwrap(),
            "-o",
            fused.to_str().unwrap(),
        ],
    ));
    let fused_output = Command::new(&fused)
        .current_dir(&root)
        .output()
        .expect("run fused executable");
    assert_eq!(ok(&fused_output), NUMBER_OUTPUT);

    let native = root.join("number-native");
    let built = morrow(
        &root,
        &[
            "build",
            file.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    );
    assert!(built.status.success(), "{}", failed(&built));
    let native_output = Command::new(&native)
        .current_dir(&root)
        .output()
        .expect("run native number executable");
    assert_eq!(ok(&native_output), NUMBER_OUTPUT);
}

#[test]
fn aliases_are_transparent_and_chain_in_any_order() {
    let (root, file) = source_file(
        "aliases",
        r#"
alias String = Text
alias Integer = Int
alias Decimal = Double
alias StringList = Text[]
type User = { name: String, age: Integer }
alias UserMap = {String: User}
alias UserID = Int
alias Name = String
alias Names = StringList
alias Later = Earlier
alias Earlier = Double
alias Handler = fn(Integer) -> String
type Boxed = { id: UserID, tags: StringList, scores: {String: Decimal}, maybe: String? }
type Point = { x: Integer, y: Integer }
alias P = Point

fn render(id: Integer) -> String { return "user-{id}" }

fn main() {
    let id: UserID = 42
    let count: Int = id
    let text: String = "Ada"
    let name: Name = text
    let ratio: Later = 2.5
    var users: UserMap = Map.new()
    users.insert("ada", User { name: name, age: id })
    let names: Names = ["Ada", "Grace"]
    let first: String = names[0]
    let flag: Boolean = true
    let handler: Handler = render
    let label = match users["ada"] {
        .Some(user) => handler(user.age),
        .None => "none"
    }
    let boxed: Boxed = {
        id: id,
        tags: names,
        scores: map { "ada": ratio },
        maybe: .Some("ready")
    }
    let point: P = P { x: 1, y: 2 }
    let built = P(3, 4)
    print("{count} {first} {flag} {label} {boxed.maybe ?? \"none\"}")
    print("{point.x} {built.y} {boxed.scores[\"ada\"] ?? 0.0}")
}
"#,
    );
    assert_eq!(
        ok(&morrow(&root, &["run", file.to_str().unwrap()])),
        "42 Ada true user-42 ready\n1 4 2.5\n"
    );
}

#[test]
fn alias_cycles_and_decimal_are_diagnosed() {
    let root = temp_root("alias-errors");
    let file = root.join("main.morrow");
    write(
        &file,
        "alias A = B\nalias B = C\nalias C = A\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T015"), "{text}");
    assert!(
        text.contains("A -> B -> C -> A") || text.contains("C -> A -> B -> C"),
        "{text}"
    );

    write(&file, "fn main() {\n    let money: Decimal = 1.0\n}\n");
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T017"), "{text}");
    assert!(text.contains("Decimal"), "{text}");
}

#[test]
fn class_declaration_styles_share_one_value_model() {
    let (root, file) = source_file(
        "classes",
        r#"
class Counter {
    value: Int = 0
    constructor(start: Int) {
        self.value = start
    }
    fn get() -> Int { self.value }
    fn add(self: mut Counter, amount: Int) {
        self.value += amount
        self.value += 1
    }
}

class Rect(width: Float, height: Float) {
    area: Float = 0.0
    init {
        self.area = self.width * self.height
    }
    fn scaled(factor: Float) -> Float { self.area * factor }
}

class Basket(items: Int)
data class Tag(label: Text)

type Vec2 = { x: Number, y: Number }
extend Vec2 {
    fn magnitude() -> Number { self.x * self.x + self.y * self.y }
}

fn main() {
    var counter = Counter(5)
    counter.add(3)
    print(counter.get())

    let rect = Rect(2.0, 3.0)
    print(rect.area)
    print(rect.scaled(2.0))

    let basket = Basket(21)
    print(basket.doubledForTest())

    let tag = Tag("morrow")
    print(tag.label)

    let v: Vec2 = { x: 3, y: 4 }
    print(v.magnitude())

    var copy = v
    copy.x = 10
    print("{v.x} {copy.x}")
}

extend Basket {
    fn doubledForTest() -> Int { self.items * 2 }
}
"#,
    );
    assert_eq!(
        ok(&morrow(&root, &["run", file.to_str().unwrap()])),
        "9\n6.0\n12.0\n42\nmorrow\n25\n3 10\n"
    );
}

#[test]
fn class_constructor_errors_are_clear() {
    let root = temp_root("class-errors");
    let file = root.join("main.morrow");

    write(
        &file,
        "class Missing {\n    value: Int\n    constructor() {}\n}\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T034"), "{text}");
    assert!(text.contains("value"), "{text}");

    write(
        &file,
        "class Pair(a: Int, b: Int) {}\nfn main() {\n    let p = Pair(1)\n}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T031"), "{text}");

    write(
        &file,
        "class Guarded {\n    value: Int\n    constructor(v: Int) { self.value = v }\n}\nfn main() {\n    let g = Guarded { value: 1 }\n}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T034"), "{text}");

    write(
        &file,
        "class Frozen {\n    value: Int = 0\n    fn bump() { self.value += 1 }\n}\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("M020"), "{text}");

    write(
        &file,
        "class Two {\n    value: Int = 0\n    init {}\n    init {}\n}\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("P0025"), "{text}");
}

#[test]
fn struct_and_cstruct_attributes_state_layout_and_ffi_intent() {
    let (root, file) = source_file(
        "struct-attrs",
        r#"
@struct
type Vec2 = { x: Number, y: Number }

@cstruct("Vector2")
extern c type CVector = { x: Float, y: Float }

@cstruct
extern c type CPoint = { x: Int, y: Int }

extern c type Plain = { flag: Bool, unit: Char }

@cstruct
type Pair = { x: Float, y: Float }

fn main() {
    var original: Vec2 = { x: 1, y: 2.5 }
    var copied = original
    copied.x = 9
    let c = CVector { x: 1.0, y: 2.0 }
    let p: Pair = Pair { x: 3.0, y: 4.0 }
    print("{original.x} {copied.x} {c.y} {p.x}")
}
"#,
    );
    assert_eq!(
        ok(&morrow(&root, &["run", file.to_str().unwrap()])),
        "1 9 2.0 3.0\n"
    );

    let root = temp_root("struct-errors");
    let file = root.join("main.morrow");
    write(
        &file,
        "@cstruct(\"Bad\")\nextern c type Bad = { label: Text }\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("T016"), "{text}");

    write(
        &file,
        "@struct\n@cstruct(\"Bad\")\ntype Bad = { x: Int }\nfn main() {}\n",
    );
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("P0025"), "{text}");

    write(&file, "@struct\nfn bad() {}\nfn main() {}\n");
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("P0025"), "{text}");

    write(&file, "@struct\nalias Bad = Int\nfn main() {}\n");
    let text = failed(&morrow(&root, &["check", file.to_str().unwrap()]));
    assert!(text.contains("P0025"), "{text}");
}

#[test]
fn map_and_record_disambiguation_does_not_use_capitalization() {
    let (root, file) = source_file(
        "braced-types",
        r#"
type Pair = { Name: Int, Count: Int }
type index = {Text: Int[]}
alias scores = {Text: Int}
type Key = Text
type Dict = {Key: Int}

fn main() {
    let pair: Pair = { Name: 1, Count: 2 }
    var idx: index = Map.new()
    idx.insert("evens", [2, 4])
    let s: scores = map { "a": 5 }
    var d: Dict = Map.new()
    d.insert("k", 7)
    print("{pair.Name} {pair.Count} {s[\"a\"] ?? 0} {d[\"k\"] ?? 0}")
    let row: Int[] = idx["evens"] ?? []
    print(row.len())
}
"#,
    );
    assert_eq!(
        ok(&morrow(&root, &["run", file.to_str().unwrap()])),
        "1 2 5 7\n2\n"
    );
}

#[test]
fn aliases_and_classes_work_across_project_packages_and_modes() {
    let root = temp_root("oop-classes");
    write(
        &root.join("morrow.toml"),
        "[package]\nname = \"realm\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[language]\noop_mode = \"hybrid\"\n",
    );
    write(
        &root.join("src/entities/player.morrow"),
        r#"package game.entities

pub alias Health = Int

pub class Player(name: Text, health: Health = 10) {
    pub fn alive() -> Bool { self.health > 0 }
    pub fn damage(self: mut Player, amount: Health) {
        self.health -= amount
    }
}
"#,
    );
    write(
        &root.join("src/main.morrow"),
        r#"package game

import game.entities as entities

fn main() {
    var player = entities.Player("Ada", 5)
    player.damage(2)
    print("{player.name} {player.health} {player.alive()}")
}
"#,
    );
    let output = ok(&morrow(&root, &["run", "src/main.morrow"]));
    assert_eq!(output, "Ada 3 true\n");

    // File mode: explicit file import only. The alias and class travel together.
    let file_root = temp_root("oop-file-classes");
    write(
        &file_root.join("morrow.toml"),
        "[package]\nname = \"file-realm\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[language]\noop_mode = \"file\"\n",
    );
    write(
        &file_root.join("src/entities/player.morrow"),
        "pub alias Health = Int\npub class Player(name: Text, health: Health) {\n    pub fn alive() -> Bool { self.health > 0 }\n}\n",
    );
    write(
        &file_root.join("src/main.morrow"),
        "import entities.player\nfn main() {\n    let player = Player(\"Grace\", 7)\n    print(\"{player.name} {player.alive()}\")\n}\n",
    );
    assert_eq!(
        ok(&morrow(&file_root, &["run", "src/main.morrow"])),
        "Grace true\n"
    );
}

#[test]
fn ffi_string_arrays_marshal_values_and_preserve_ownership() {
    let target = morrow_native::host_target();
    let Some(compiler) = morrow_native::find_compiler(&target, None) else {
        return;
    };
    let architecture = match target.architecture {
        "x86" | "i686" => "x86",
        other => other,
    };
    let platform = match target.os {
        "windows" => format!("windows-{architecture}-mingw"),
        other => format!("{other}-{architecture}"),
    };
    let root = temp_root("ffi-string-arrays");
    let library = root.join("lib");
    let headers = library.join("headers");
    let native = library.join("native").join(&platform);
    write(
        &library.join("morrow.toml"),
        "[package]\nname = \"ffi_test\"\nversion = \"0.1.0\"\nkind = \"native-library\"\n",
    );
    write(
        &headers.join("ffi_test.h"),
        r#"#ifndef FFI_TEST_H
#define FFI_TEST_H
#include <stdbool.h>
typedef struct FilePathList {
    unsigned int count;
    char **paths;
} FilePathList;
const char *EchoText(const char *text);
FilePathList LoadDirectoryFiles(const char *dirPath);
FilePathList LoadEmptyFiles(void);
void UnloadDirectoryFiles(FilePathList files);
FilePathList LoadDroppedFiles(void);
void UnloadDroppedFiles(FilePathList files);
char **LoadTextLines(const char *text, int *count);
void UnloadTextLines(char **text, int lineCount);
char *TextJoin(char **textList, int count, const char *delimiter);
const char *FfiStats(void);
#endif
"#,
    );
    let c_source = root.join("ffi_test.c");
    write(
        &c_source,
        r#"#include "ffi_test.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static int live_files = 0;
static int live_lines = 0;
static char *dup_text(const char *s) {
    size_t n = strlen(s) + 1;
    char *p = (char *)malloc(n);
    if (p) memcpy(p, s, n);
    return p;
}
const char *EchoText(const char *text) { return text; }
static FilePathList make_files(const char *a, const char *b) {
    FilePathList files;
    files.count = 2;
    files.paths = (char **)malloc(2 * sizeof(char *));
    files.paths[0] = dup_text(a);
    files.paths[1] = dup_text(b);
    live_files++;
    return files;
}
FilePathList LoadDirectoryFiles(const char *dirPath) {
    (void)dirPath;
    return make_files("alpha.txt", "beta.txt");
}
FilePathList LoadEmptyFiles(void) {
    FilePathList files;
    files.count = 0;
    files.paths = NULL;
    live_files++;
    return files;
}
void UnloadDirectoryFiles(FilePathList files) {
    for (unsigned int i = 0; i < files.count; i++) free(files.paths[i]);
    free(files.paths);
    live_files--;
}
FilePathList LoadDroppedFiles(void) { return make_files("drop1.txt", "drop2.txt"); }
void UnloadDroppedFiles(FilePathList files) { UnloadDirectoryFiles(files); }
char **LoadTextLines(const char *text, int *count) {
    (void)text;
    *count = 2;
    char **lines = (char **)malloc(2 * sizeof(char *));
    lines[0] = dup_text("one");
    lines[1] = dup_text("two");
    live_lines++;
    return lines;
}
void UnloadTextLines(char **text, int lineCount) {
    for (int i = 0; i < lineCount; i++) free(text[i]);
    free(text);
    live_lines--;
}
char *TextJoin(char **textList, int count, const char *delimiter) {
    size_t total = 1;
    for (int i = 0; i < count; i++) {
        total += strlen(textList[i]) + (i ? strlen(delimiter) : 0);
    }
    char *out = (char *)malloc(total);
    out[0] = '\0';
    for (int i = 0; i < count; i++) {
        if (i) strcat(out, delimiter);
        strcat(out, textList[i]);
    }
    return out;
}
const char *FfiStats(void) {
    static char buffer[64];
    snprintf(buffer, sizeof buffer, "files=%d lines=%d", live_files, live_lines);
    return buffer;
}
"#,
    );
    let object = root.join("ffi_test.o");
    std::fs::create_dir_all(&native).unwrap();
    let archive = native.join("libffi_test.a");
    let compiled = compiler
        .command()
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-c", "-I"])
        .arg(&headers)
        .arg(&c_source)
        .arg("-o")
        .arg(&object)
        .output()
        .expect("compile C fixture");
    assert!(
        compiled.status.success(),
        "fixture compile failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let archived = Command::new("ar")
        .args(["rcs"])
        .arg(&archive)
        .arg(&object)
        .output()
        .expect("create static library");
    assert!(
        archived.status.success(),
        "fixture archive failed: {}",
        String::from_utf8_lossy(&archived.stderr)
    );
    write(
        &root.join("morrow.toml"),
        "[package]\nname = \"ffitest\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[dependencies]\nffi_test = { path = \"lib\" }\n",
    );
    write(
        &root.join("src/main.morrow"),
        r#"use ffi_test

fn main() {
    print(EchoText("hello"))
    let joined = TextJoin(["a", "b", "c"], 3, "-")
    print(joined)
    let empty: List<Text> = []
    print(TextJoin(empty, 0, ","))
    let files = LoadDirectoryFiles(".")
    print(files.count)
    print(files.paths.len())
    print(files.paths[0])
    print(files.paths[1])
    UnloadDirectoryFiles(files)
    let none = LoadEmptyFiles()
    print(none.count)
    print(none.paths.len())
    UnloadDirectoryFiles(none)
    let dropped = LoadDroppedFiles()
    print(dropped.paths[0])
    UnloadDroppedFiles(dropped)
    var count: List<Int> = [0]
    let lines = LoadTextLines("x", count)
    print(count[0])
    print(lines.len())
    print(lines[0])
    UnloadTextLines(lines, count[0])
    print(FfiStats())
}
"#,
    );
    let c_path = root.join("generated.c");
    let executable = root.join("app");
    let built = morrow(
        &root,
        &[
            "build",
            "--native",
            "--emit-c",
            c_path.to_str().unwrap(),
            "-o",
            executable.to_str().unwrap(),
            "src/main.morrow",
        ],
    );
    assert!(
        built.status.success(),
        "native build failed: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let strict = compiler
        .command()
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-Wno-unused-function",
            "-I",
        ])
        .arg(&headers)
        .arg("-c")
        .arg(&c_path)
        .arg("-o")
        .arg(root.join("generated.o"))
        .output()
        .expect("strict compile of generated C");
    assert!(
        strict.status.success(),
        "generated C warnings or errors: {}",
        String::from_utf8_lossy(&strict.stderr)
    );
    let executed = Command::new(&executable).output().expect("run native app");
    assert!(
        executed.status.success(),
        "app failed: {}",
        String::from_utf8_lossy(&executed.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&executed.stdout),
        "hello\na-b-c\n\n2\n2\nalpha.txt\nbeta.txt\n0\n0\ndrop1.txt\n2\n2\none\nfiles=0 lines=0\n"
    );
}

#[test]
fn assignment_forms_match_across_vm_models_and_native_supported_subset() {
    let source = r#"type Point = { x: Int, y: Int }
var total: Int = 1
var tally: Int = 5
var numbers: List<Int> = [1, 2]
var calls: Int = 0

fn bump(p: mut Int) {
    p += 1
}
fn next() -> Int {
    calls += 1
    return calls
}

class Box(value: Int) {
    pub fn add(self: mut Box, n: Int) {
        self.value += n
    }
}

fn main() {
    total = 7
    tally += 3
    numbers[1] += 5
    bump(numbers[0])
    var p = Point { x: 1, y: 2 }
    p.x += 3
    p.y = next()
    var b = Box(1)
    b.add(4)
    var m: Map<Text, Int> = map { "a": 1 }
    m["a"] += 2
    m["b"] = 4
    var mi: Map<Int, Text> = Map.new()
    mi[1] = "one"
    var xs = [1, 2]
    xs[0] = next()
    var ys = [1, 2]
    ys[0] += next()
    for mut n in numbers {
        n += 10
    }
    print("{total} {tally} {numbers} {p.x} {p.y} {b.value} {m[\"a\"] ?? 0} {m[\"b\"] ?? 0} {mi[1] ?? \"?\"} {xs} {ys} {calls}")
}
"#;
    let expected = "7 8 [12, 17] 4 1 5 3 4 one [2, 2] [4, 2] 3\n";
    let (root, file) = source_file("assignments-cross-model", source);
    let temp = file.to_str().unwrap();

    assert_eq!(ok(&morrow(&root, &["run", temp])), expected);
    assert_eq!(ok(&morrow(&root, &["run", "--bytecode", temp])), expected);

    let image = root.join("assignments.mbc");
    ok(&morrow(
        &root,
        &["build", "--bytecode", temp, "-o", image.to_str().unwrap()],
    ));
    assert_eq!(
        ok(&morrow(&root, &["vm", image.to_str().unwrap()])),
        expected
    );

    let project = temp_root("assignments-package");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"Assignments\"\nversion = \"0.1.0\"\nkind = \"application\"\n",
    );
    write(&project.join("src/main.morrow"), source);
    let archive = project.join("assignments.mpk");
    ok(&morrow(
        &project,
        &["package", ".", "--out", archive.to_str().unwrap()],
    ));
    assert_eq!(
        ok(&morrow(&project, &["vm", archive.to_str().unwrap()])),
        expected
    );

    let fused = root.join("assignments-fused");
    ok(&morrow(
        &root,
        &["build", "--fused", temp, "-o", fused.to_str().unwrap()],
    ));
    let fused_run = Command::new(&fused).output().expect("run fused executable");
    assert_eq!(ok(&fused_run), expected);

    let native_source = r#"type Point = { x: Int, y: Int }
var total: Int = 1
fn main() {
    total = 7
    total += 2
    var p = Point { x: 1, y: 2 }
    p.x = 9
    p.y += 3
    print("{total} {p.x} {p.y}")
}
"#;
    let (native_root, native_file) = source_file("assignments-native", native_source);
    let native_expected = "9 9 5\n";
    assert_eq!(
        ok(&morrow(
            &native_root,
            &["run", native_file.to_str().unwrap()]
        )),
        native_expected
    );
    let native = native_root.join("assignments-native");
    ok(&morrow(
        &native_root,
        &[
            "build",
            native_file.to_str().unwrap(),
            "-o",
            native.to_str().unwrap(),
        ],
    ));
    let native_run = Command::new(&native)
        .output()
        .expect("run native executable");
    assert_eq!(ok(&native_run), native_expected);
}

#[test]
fn project_defaults_paths_shadowing_and_number_narrowing_match_vm_models() {
    let project = temp_root("flappy-inputs");
    write(
        &project.join("morrow.toml"),
        "[package]\nname = \"RegProj\"\nversion = \"0.1.0\"\nkind = \"application\"\n\n[syntax]\nleniency = \"slight\"\n",
    );
    write(
        &project.join("src/Config.morrow"),
        "type Config = {\n    gravity: Number = 900,\n    pipeSpeed: Number = 200\n}\n",
    );
    write(
        &project.join("src/GameState.morrow"),
        "enum GameState {\n    Playing,\n    Start,\n    Gameover\n}\n",
    );
    write(
        &project.join("src/Player.morrow"),
        "type Player = {\n    y: Number = 244,\n    angle: Number = 0,\n    name: Text = \"bird\",\n    flag: Bool = false\n}\n",
    );
    write(
        &project.join("src/Box.morrow"),
        "type Box = {\n    value: Int = 7\n}\n",
    );
    write(
        &project.join("src/main.morrow"),
        r#"var CONFIG: Config
var player: Player
var state: GameState = .Start
var score: Number = 0
var boxes: Box[] = []
var seen: Int = 0

fn input() {
    print("user input called")
    seen += 1
}

fn takesInt(n: Int) -> Int { return n }

fn update() {
    input()
    score += 0.75
    player.y -= 1
    print("gravity {CONFIG.gravity} speed {CONFIG.pipeSpeed} player {player.y} {player.angle} {player.name} {player.flag}")
    var local: Box
    local.value += 2
    print("local {local.value} boxes {boxes.len()}")
    let rounded: Int = score
    print("converted {rounded} takes {takesInt(score)}")
    if state == GameState.Playing { print("playing") } else { print("not playing") }
    state = GameState.Playing
    if state == GameState.Playing { print("now playing") }
    boxes.add(local)
    print("boxes {boxes.len()} score {score} seen {seen}")
}

fn main() { update() }
"#,
    );
    let expected = concat!(
        "user input called\n",
        "gravity 900 speed 200 player 243 0 bird false\n",
        "local 9 boxes 0\n",
        "converted 0 takes 0\n",
        "not playing\n",
        "now playing\n",
        "boxes 1 score 0.75 seen 1\n"
    );
    let main = "src/main.morrow";
    assert_eq!(ok(&morrow(&project, &["run", main])), expected);
    assert_eq!(
        ok(&morrow(&project, &["run", "--bytecode", main])),
        expected
    );

    let image = project.join("regproj.mbc");
    ok(&morrow(
        &project,
        &["build", "--bytecode", main, "-o", image.to_str().unwrap()],
    ));
    assert_eq!(
        ok(&morrow(&project, &["vm", image.to_str().unwrap()])),
        expected
    );

    let fused = project.join("regproj-fused");
    ok(&morrow(
        &project,
        &["build", "--fused", main, "-o", fused.to_str().unwrap()],
    ));
    let fused_run = Command::new(&fused).output().expect("run fused executable");
    assert_eq!(ok(&fused_run), expected);
}
