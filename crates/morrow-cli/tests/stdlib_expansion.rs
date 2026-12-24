//! End-to-end tests for the major standard-library expansion: core
//! combinators, text/encoding/regex, collection algorithms and lazy iterators,
//! data formats, path/time/system helpers, the command-line parser and
//! terminal toolkit, streamed filesystem access, environment, processes and
//! clocks. Every runnable program is checked on the interpreter, bytecode VM,
//! standalone VM and fused executable; diagnostics, purity, mutation, runtime
//! errors and native `N001` refusals are covered separately.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let index = COUNTER.fetch_add(1, Ordering::SeqCst);
    let directory = std::env::temp_dir().join(format!(
        "morrow-expansion-{}-{label}-{index}",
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

fn morrow_with_stdin(cwd: &Path, args: &[&str], input: &str) -> Output {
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
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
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

fn run_direct(executable: &Path, cwd: &Path, args: &[&str]) -> Output {
    let home = cwd.join(".home");
    Command::new(executable)
        .args(args)
        .current_dir(cwd)
        .env("MORROW_HOME", &home)
        .env("HOME", &home)
        .output()
        .unwrap_or_else(|error| panic!("{}: {error}", executable.display()))
}

/// Run one program on all four local execution models and require identical
/// output. Returns the shared output.
fn assert_models_agree(directory: &Path, file: &Path, args: &[&str]) -> String {
    let path = file.to_str().unwrap();
    let mut run_args = vec!["run", path];
    run_args.extend_from_slice(args);
    let interpreter = morrow(directory, &run_args);
    assert!(
        interpreter.status.success(),
        "interpreter stderr: {}",
        stderr(&interpreter)
    );
    let expected = stdout(&interpreter);

    let mut bytecode_run_args = vec!["run", "--bytecode", path];
    bytecode_run_args.extend_from_slice(args);
    let temporary_vm = morrow(directory, &bytecode_run_args);
    assert!(
        temporary_vm.status.success(),
        "bytecode run stderr: {}",
        stderr(&temporary_vm)
    );
    assert_eq!(stdout(&temporary_vm), expected, "{path}: run --bytecode");

    let image = directory.join("stdlib-expansion.mbc");
    let build = morrow(
        directory,
        &["build", "--bytecode", path, "-o", image.to_str().unwrap()],
    );
    assert!(build.status.success(), "bytecode build: {}", stderr(&build));
    let mut vm_args = vec!["vm", image.to_str().unwrap()];
    vm_args.extend_from_slice(args);
    let standalone = morrow(directory, &vm_args);
    assert!(
        standalone.status.success(),
        "standalone VM stderr: {}",
        stderr(&standalone)
    );
    assert_eq!(stdout(&standalone), expected, "{path}: standalone VM");

    let fused = directory.join("stdlib-expansion-fused");
    let build = morrow(
        directory,
        &["build", "--fused", path, "-o", fused.to_str().unwrap()],
    );
    assert!(build.status.success(), "fused build: {}", stderr(&build));
    let fused_run = run_direct(&fused, directory, args);
    assert!(
        fused_run.status.success(),
        "fused stderr: {}",
        stderr(&fused_run)
    );
    assert_eq!(stdout(&fused_run), expected, "{path}: fused");

    expected
}

const PARITY_SOURCE: &str = r##"fn double(x: Int) -> Int { return x * 2 }

fn main() {
    let present: Option<Int> = .Some(4)
    let absent: Option<Int> = .None
    print(present.mapOr(0, |x| x + 1))
    print(present.okOr(ParseError.Invalid("missing")).isOk())
    print(absent.okOr(ParseError.Invalid("missing")).isErr())
    print(present.contains(4))
    print(present.contains(5))
    print(present.zip(.Some(9)))
    let noInt: Option<Int> = .None
    print(present.zip(noInt))
    print(absent.or(.Some(7)))
    print(present.expect("present"))
    let kept = present.inspect(|x| print("inspect-option {x}"))
    print(kept)

    let good: Result<Int, ParseError> = .Ok(3)
    let bad: Result<Int, ParseError> = .Err(ParseError.Invalid("bad"))
    print(good.unwrap())
    print(good.expect("good"))
    print(bad.mapOr(-1, |x| x * 2))
    print(good.mapOr(-1, |x| x * 2))
    print(bad.or(.Ok(8)).unwrap())
    print(good.inspect(|x| print("inspect-result {x}")).isOk())

    print(std.core.toText(42))
    print(std.core.typeName(3))
    print(std.core.identity("same"))
    print(std.core.compare(1, 2))
    print(std.core.compare("b", "a"))
    print(std.core.compare(5, 5))

    print(5.toText())
    print(5.toFloat())
    print((-7).abs())
    print((-7).sign())
    print(4.isEven())
    print(4.isOdd())
    print(2.pow(10))
    print(15.clamp(0, 10))
    print(3.min(9))
    print(3.max(9))
    print(2.5.toInt())
    print((-2.5).toInt())
    print(2.6.roundToInt())
    print(1.5.isFinite())
    print(2.5.min(1.5))
    print(20.0.clamp(0.0, 10.0))
    print(true.toText())
    print(true.toInt())
    print('A'.isAlphabetic())
    print('7'.isDigit())
    print(' '.isWhitespace())
    print('A'.isUpper())
    print('A'.isAscii())
    print('a'.toUpper())
    print('a'.toInt())

    let text = "  hello world  "
    print(text.trimStart().trimEnd())
    print("café".byteLen())
    print("café".len())
    print("abc".reverse())
    print("hé".repeat(2))
    print("7".padStart(3, "0"))
    print("7".padEnd(3, "."))
    print("hello world".capitalize())
    print("foo bar foo".replaceFirst("foo", "baz"))
    print("prefix-body".stripPrefix("prefix-"))
    print("body.txt".stripSuffix(".txt"))
    print("a-b-c".count("-"))
    print(" one  two ".words())
    print("   ".isBlank())
    print("3.25".parseFloat())
    print("nope".parseFloat().isErr())
    print(Float.parse("1.5").unwrap())
    print(Bool.parse("TRUE").unwrap())
    print(Bool.parse("maybe").isErr())
    print(Int.parse("42").unwrap())
    print(Json.isValid("\{\"a\": 1\}"))
    print(Json.isValid("\{bad"))

    var builder = TextBuilder.new()
    builder.append("n=")
    builder.appendInt(42)
    builder.append(", f=")
    builder.appendFloat(1.5)
    builder.append(", b=")
    builder.appendBool(true)
    print(builder.build())

    print(std.text.encodeUrl("a b&c"))
    print(std.text.decodeUrl("a%20b%26c").unwrap())
    print(std.text.decodeUrl("%zz").isErr())
    let utf16 = std.text.encodeUtf16("héllo")
    print(utf16)
    print(std.text.decodeUtf16(utf16).unwrap())
    print(std.text.decodeUtf16(List.of(0xD800)).isErr())
    print(std.text.encodeHexBytes(List.of(1, 15, 255)).unwrap())
    print(std.text.decodeHexBytes("01FF").unwrap())
    print(std.text.encodeBase64Bytes(List.of(104, 105)).unwrap())
    print(std.text.decodeBase64Bytes("aGk=").unwrap())
    print(std.text.decodeBase64Bytes("***").isErr())

    print(std.text.regexIsValid("[a-z]+"))
    print(std.text.regexIsValid("("))
    print(std.text.regexMatch("abc123", "[0-9]+").unwrap())
    print(std.text.regexFind("abc123", "[0-9]+").unwrap())
    print(std.text.regexFindIndex("abc123", "[0-9]+").unwrap())
    print(std.text.regexFindAll("a1b22", "[0-9]+").unwrap())
    print(std.text.regexReplace("a1b2", "([0-9])", "<$1>").unwrap())
    print(std.text.regexSplit("a1b2c", "[0-9]").unwrap())
    print(std.text.regexMatch("abc", "(").isErr())
    let digits = Regex.new("[0-9]+").unwrap()
    print(digits.pattern())
    print(Regex.new("([a-z]+)-([0-9]+)").unwrap().groupCount())
    print(digits.isMatch("abc123"))
    print(digits.find("abc123"))
    print(digits.findIndex("abc123"))
    print(digits.findAll("a1b22"))
    print(digits.replace("a1b2", "#"))
    print(digits.split("a1b2c"))

    let nums = List.of(1, 2, 3, 4, 5)
    print(nums.iter().filter(|x| x % 2 == 0).map(|x| x * x).toList())
    print(nums.iter().skip(1).take(2).sum())
    print(nums.iter().takeWhile(|x| x < 4).toList())
    print(nums.iter().dropWhile(|x| x < 4).toList())
    print(nums.iter().enumerate().toList())
    print(nums.iter().zip(List.of(10, 20, 30).iter()).toList())
    print(nums.iter().flatMap(|x| List.of(x, -x)).take(6).toList())
    print(nums.iter().chain(List.of(6, 7).iter()).toList())
    print(nums.iter().fold(0, |acc, x| acc + x))
    print(nums.iter().reduce(|a, b| a * b))
    print(nums.iter().any(|x| x > 4))
    print(nums.iter().all(|x| x > 0))
    print(nums.iter().find(|x| x > 2))
    print(nums.iter().first())
    print(nums.iter().last())
    print(nums.iter().join("-"))
    print(nums.iter().sum())
    print(nums.iter().product())
    print(nums.iter().min())
    print(nums.iter().max())
    print(nums.iter().toSet())
    print(nums.iter().toQueue())
    print(nums.iter().toStack())
    print(nums.iter().toDeque())
    var lazy = nums.iter()
    print(lazy.peek())
    print(lazy.next())
    print(lazy.next())
    print(lazy.toList())
    var emptyIter: Iterator<Int> = Iterator.new()
    print(emptyIter.next())
    print(Iterator.of("a", "b").map(|s| s.toUpper()).toList())
    var total = 0
    for value in List.of(1, 2, 3).iter() {
        total += value
    }
    print(total)

    print(nums.sum())
    print(nums.product())
    print(nums.min())
    print(nums.max())
    print(nums.minBy(|x| -x))
    print(nums.maxBy(|x| -x))
    print(nums.partition(|x| x % 2 == 0))
    print(nums.groupBy(|x| x % 2))
    print(List.of(1, 2, 1, 3).distinct())
    print(List.of(1, 2).zip(List.of("a", "b")))
    print(List.of(1, 2, 3).enumerate())
    print(List.of(1, 2, 3, 4).windowed(2))
    print(List.of(1, 2, 3, 4).windowed(9))
    print(List.of(3, 1, 2).sortedDescending())
    print(List.of(1, 2, 3).binarySearch(2))
    print(List.of(1, 2, 3).binarySearch(9))
    print(List.of(1, 2).intersperse(0))
    print(List.of(List.of(1), List.of(2, 3)).flatten())
    var sorted = List.of(3, 1, 2)
    sorted.sortDescending()
    print(sorted)
    var dynamic = List.of(3, 1, 2)
    dynamic.sort()
    print(dynamic)

    var map: Map<Text, Int> = Map.new()
    map.insert("a", 1)
    map.insert("b", 5)
    print(map.getOrInsert("a", 9))
    print(map.getOrInsert("c", 3))
    print(map.iter().toList())
    print(map.filter(|v| v > 1))
    print(map.mapKeys(|k| k.toUpper()))
    print(map.invert())

    let set = Set.of(1, 2, 3)
    print(set.iter().toList())
    print(set.toList())
    print(set.first())
    print(set.map(|x| x * 2))
    print(set.filter(|x| x % 2 == 1))
    print(set.fold(0, |a, x| a + x))
    print(set.any(|x| x > 2))
    print(set.all(|x| x > 0))
    print(set.count(|x| x % 2 == 0))
    print(set.isDisjointFrom(Set.of(4, 5)))
    print(set.isDisjointFrom(Set.of(3, 4)))
    print(Queue.of(1, 2).iter().toList())
    print(Queue.of(1, 2).toList())
    print(Stack.of(1, 2).toList())
    print(Deque.of(1, 2).toList())

    print((1..5).isEmpty())
    print((1..5).values())
    print((1..=5).values())
    print((1..=5).iter().filter(|x| x % 2 == 1).toList())
    print((1..5).first())
    print((1..5).last())
    print((5..5).first())
    print((1..5).iter().count())

    print(std.collections.zip(List.of(1, 2), List.of("a", "b")))
    print(std.collections.enumerate(List.of("x", "y")))
    print(std.collections.flatten(List.of(List.of(1), List.of(2))))
    print(std.collections.unique(List.of(1, 1, 2)))
    print(std.collections.groupBy(List.of(1, 2, 3, 4), |x| x % 2))
    print(std.collections.partition(List.of(1, 2, 3, 4), |x| x > 2))
    print(std.collections.binarySearch(List.of(1, 2, 3), 3))
    print(std.collections.sort(List.of(3, 1, 2)))
    print(std.collections.sortBy(List.of("bb", "a", "ccc"), |s| s.len()))
    print(std.collections.reverse(List.of(1, 2, 3)))
    print(std.collections.intersperse(List.of(1, 2), 0))

    print(std.math.log(8.0, 2.0))
    print(std.math.fract(2.75))
    print(std.math.wrap(11.0, 0.0, 10.0))
    print(std.math.wrap(-1.0, 0.0, 10.0))
    print(std.math.roundTo(3.14159, 2))
    print(std.math.approxEqual(1.0, 1.001, 0.01))
    print(std.math.moveTowards(0.0, 10.0, 3.0))
    print(std.math.moveTowards(0.0, 2.0, 3.0))
    std.math.seed(7)
    let shuffled = std.math.shuffle(List.of(1, 2, 3, 4, 5))
    print(shuffled.len())
    print(shuffled.sorted())
    print(std.math.randomChoice(List.of(9, 9, 9)))
    print(std.math.randomChoice(List.of()))
}
"##;

#[test]
fn expanded_stdlib_matches_across_all_execution_models() {
    let (directory, file) = source_file("parity", PARITY_SOURCE);
    let output = assert_models_agree(&directory, &file, &[]);

    for expected in [
        "5\n",
        "true\n",
        "Some([4, 9])\n",
        "Some(7)\n",
        "inspect-option 4\n",
        "inspect-result 3\n",
        "n=42, f=1.5, b=true\n",
        "010fff\n",
        "[1, 255]\n",
        "aGk=\n",
        "[104, 105]\n",
        "a<1>b<2>\n",
        "[a, b, c]\n",
        "[[0, 1], [1, 2], [2, 3], [3, 4], [4, 5]]\n",
        "[[1, 10], [2, 20], [3, 30]]\n",
        "[1, -1, 2, -2, 3, -3]\n",
        "Some(120)\n",
        "[1, 2, 3, 4, 5, 6, 7]\n",
        "1-2-3-4-5\n",
        "Queue[1, 2, 3, 4, 5]\n",
        "Stack[1, 2, 3, 4, 5]\n",
        "Deque[1, 2, 3, 4, 5]\n",
        "..\n",
        "[1, 2, 3, 4, 5]\n",
        "[1, 3, 5]\n",
        "{1: [1, 3], 0: [2, 4]}\n",
        "[[3, 4], [1, 2]]\n",
        "3.0\n",
        "0.75\n",
        "1.0\n",
        "9.0\n",
        "3.14\n",
        "Some(9)\n",
        "Option.None\n",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in output:\n{output}"
        );
    }
    assert!(!output.contains("panic"), "{output}");
}

const DATA_TIME_CLI_SOURCE: &str = r#"fn main() {
    let csv = "name,age\n\"Ada, A.\",36\nLinus,55"
    let rows = std.data.parseCsv(csv).unwrap()
    print(rows)
    print(std.data.formatCsv(rows))
    print(std.data.parseCsvWith("a|b\n1|2", "|").unwrap())
    print(std.data.formatCsvWith(List.of(List.of("a", "b|")), "|"))
    print(std.data.parseCsv("\"unterminated").isErr())
    print(std.data.parseCsvWith("a", "||").isErr())

    let toml = "title = \"Morrow\"\ncount = 3\nactive = true\n"
    let parsed = std.data.parseToml(toml).unwrap()
    print(parsed.text("title"))
    print(parsed.int("count"))
    print(parsed.bool("active"))
    print(std.data.formatToml(parsed).unwrap().contains("count = 3"))
    print(std.data.parseToml("key = ").isErr())
    print(std.data.formatToml(List.of(1, 2)).isErr())

    let xml = "<root id=\"1\"><item>hi</item><item>bye</item></root>"
    let tree = std.data.parseXml(xml).unwrap()
    print(tree.text("tag"))
    let attributes = tree.object("attributes").unwrap()
    print(attributes.get("id").unwrap().asText())
    let children = tree.array("children").unwrap()
    print(children.len())
    let formatted = std.data.formatXml(tree).unwrap()
    print(formatted.contains("<item>hi</item>"))
    print(formatted.contains("id=\"1\""))
    print(std.data.parseXml("<root>").isErr())
    print(std.data.formatXml(Json.parse("\"x\"").unwrap()).isErr())

    print(std.time.formatIso(0))
    print(std.time.formatIso(86_400_123))
    print(std.time.parseIso("1970-01-02T00:00:00Z").unwrap())
    print(std.time.parseIso("1970-01-02T00:00:00.500Z").unwrap())
    print(std.time.parseIso("not a date").isErr())
    print(std.time.year(0))
    print(std.time.month(0))
    print(std.time.day(0))
    print(std.time.hour(3_600_000))
    print(std.time.minute(120_000))
    print(std.time.second(5_000))
    print(std.time.millisecond(123))
    print(std.time.weekday(0))
    print(std.time.dayOfYear(31 * 86_400_000))
    print(std.time.formatDuration(3723000))
    print(std.time.formatDuration(-1500))
    print(std.time.isLeapYear(2024))
    print(std.time.isLeapYear(1900))
    print(std.time.daysInMonth(2024, 2))
    print(std.time.fromParts(2024, 2, 29, 12, 30, 0).unwrap())
    print(std.time.formatIso(std.time.fromParts(2024, 2, 29, 12, 30, 0).unwrap()))
    print(std.time.fromParts(2023, 2, 29, 0, 0, 0).isErr())
    print(std.time.fromParts(2024, 13, 1, 0, 0, 0).isErr())
    print(std.time.startOfDay(90_061_000))

    print(std.sys.osName().len() > 0)
    print(std.sys.arch().len() > 0)
    print(std.sys.family() == "unix" || std.sys.family() == "windows")
    print(std.sys.pathSeparator().len() > 0)
    print(std.sys.lineSeparator().len() > 0)

    print(std.cli.bold("hi"))
    print(std.cli.dim("hi"))
    print(std.cli.underline("hi"))
    print(std.cli.red("hi"))
    print(std.cli.green("hi"))
    print(std.cli.yellow("hi"))
    print(std.cli.blue("hi"))
    print(std.cli.magenta("hi"))
    print(std.cli.cyan("hi"))
    print(std.cli.white("hi"))
    print(std.cli.gray("hi"))
    print(std.cli.colorEnabled() == true || std.cli.colorEnabled() == false)
    print(std.cli.table(List.of("name", "n"), List.of(List.of("Ada", "1"), List.of("Bob", "20"))))
    print(std.cli.progressBar("load", 5, 10, 10))
    print(std.cli.progressBar("done", 10, 10, 4))
    print(std.cli.spinner(0, "working"))
    print(std.cli.clearLine().len() > 0)
    print(std.cli.clearScreen().len() > 0)
    print(std.cli.cursorUp(2))
    print(std.cli.cursorDown(1))
    print(std.cli.cursorToColumn(4))
    print(std.cli.cursorUp(0).isEmpty())

    var parser = ArgParser.new("demo", "A demo tool")
    parser.flag("verbose", "v", "Verbose output")
    parser.option("output", "o", "Output path")
    parser.option("tag", "t", "Tag value")
    parser.positional("input", "Input file", true)
    var build = ArgParser.new("build", "Build the project")
    build.flag("release", "r", "Release mode")
    build.positional("target", "Build target", false)
    parser.command("build", "Build the project", build)
    let help = parser.help()
    print(help.contains("demo"))
    print(help.contains("-h, --help"))
    print(help.contains("-v, --verbose"))
    print(help.contains("-o, --output <value>"))
    print(help.contains("build"))
    let parsedArgs = parser.parse(List.of("-v", "-o", "out.txt", "--tag", "a", "--tag", "b", "main.morrow")).unwrap()
    print(parsedArgs.flag("verbose"))
    print(parsedArgs.flag("missing"))
    print(parsedArgs.option("output"))
    print(parsedArgs.option("missing"))
    print(parsedArgs.optionOr("missing", "fallback"))
    print(parsedArgs.optionAll("tag"))
    print(parsedArgs.positional(0))
    print(parsedArgs.positional(5))
    print(parsedArgs.positionals())
    print(parsedArgs.command())
    print(parsedArgs.commandArgs().isNone())
    print(parsedArgs.help())
    let sub = parser.parse(List.of("build", "-r", "linux")).unwrap()
    print(sub.command())
    print(sub.flag("verbose"))
    print(sub.commandArgs().unwrap().flag("release"))
    print(sub.commandArgs().unwrap().positional(0))
    let helpRequest = parser.parse(List.of("--help")).unwrap()
    print(helpRequest.help())
    print(parser.parse(List.of("--unknown")).isErr())
    print(parser.parse(List.of()).isErr())
    print(parser.parse(List.of("build", "--bogus")).isErr())
}
"#;

#[test]
fn data_formats_time_system_cli_and_arg_parser_match_all_models() {
    let (directory, file) = source_file("data-cli", DATA_TIME_CLI_SOURCE);
    let output = assert_models_agree(&directory, &file, &[]);
    for expected in [
        "[[name, age], [Ada, A., 36], [Linus, 55]]\n",
        "name,age\n\"Ada, A.\",36\nLinus,55\n",
        "[[a, b], [1, 2]]\n",
        "a|\"b|\"\n",
        "Some(Morrow)\nSome(3)\nSome(true)\n",
        "Some(root)\nSome(1)\n2\n",
        "1970-01-01T00:00:00.000Z\n1970-01-02T00:00:00.123Z\n86400000\n86400500\n",
        "1h 2m 3s\n-1s 500ms\n",
        "name  n\nAda   1\nBob   20\n",
        "load [#####-----] 50% (5/10)\ndone [####] 100% (10/10)\n",
        "| working\n",
        "Some(out.txt)\nOption.None\nfallback\n[a, b]\nSome(main.morrow)\nOption.None\n[main.morrow]\nOption.None\n",
        "true\nfalse\nSome(build)\nfalse\ntrue\nSome(linux)\n",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in output:\n{output}"
        );
    }
}

fn filesystem_source(directory: &Path) -> String {
    let root = directory.join("sandbox");
    let root_text = root.to_string_lossy().replace('\\', "\\\\");
    format!(
        r#"fn main(fs: Fs, args: Args) throws IOError {{
    let root = "{root_text}"
    print(fs.exists(root))
    fs.createDir(root)?
    fs.createDirAll(std.fs.join(root, "nested/deep"))?
    print(fs.isDir(root))
    let file = std.fs.join(root, "notes.txt")
    fs.writeText(file, "alpha\nbeta\n")?
    fs.appendText(file, "gamma\n")?
    print(fs.exists(file))
    print(fs.isFile(file))
    print(fs.size(file)?)
    print(fs.readText(file)? == "alpha\nbeta\ngamma\n")
    var reader = fs.openRead(file)?
    print(reader.readLine()?)
    print(reader.readLine()?)
    print(reader.readLine()?)
    print(reader.readLine()?)
    print(reader.isClosed())
    reader.close()?
    print(reader.isClosed())
    print(reader.readLine().isErr())
    print(reader.close().isErr())

    let out = std.fs.join(root, "nested/out.txt")
    var writer = fs.openWrite(out)?
    writer.writeLine("one")?
    writer.writeLine("two")?
    writer.flush()?
    writer.close()?
    var appender = fs.openAppend(out)?
    appender.write("three\n")?
    appender.writeBytes(List.of(65, 66))? 
    appender.close()?
    print(fs.readText(out)?)
    var binary = fs.openRead(out)?
    print(binary.readBytes(3)?)
    print(binary.readBytes(100)?)
    binary.close()?

    let copyTarget = std.fs.join(root, "copy.txt")
    fs.copy(file, copyTarget)?
    print(fs.readText(copyTarget)? == fs.readText(file)?)
    let moved = std.fs.join(root, "moved.txt")
    fs.rename(copyTarget, moved)?
    print(fs.exists(copyTarget))
    print(fs.exists(moved))

    print(fs.listDir(root)?)
    let walked = fs.walk(root)?
    print(walked.len() >= 3)
    print(walked.contains(std.fs.join(root, "notes.txt")))
    print(walked.contains(std.fs.join(root, "nested/out.txt")))

    let bytesFile = std.fs.join(root, "bytes.bin")
    fs.writeBytes(bytesFile, List.of(0, 1, 127, 255))?
    print(fs.readBytes(bytesFile)?)
    print(fs.writeBytes(bytesFile, List.of(256)).isErr())
    print(fs.writeBytes(bytesFile, List.of(-1)).isErr())
    print(fs.writeText(std.fs.join(root, "bad/place/file.txt"), "x").isErr())
    print(fs.openRead(std.fs.join(root, "missing.txt")).isErr())
    print(fs.rename(std.fs.join(root, "missing.txt"), moved).isErr())
    print(fs.removeDir(std.fs.join(root, "nested")).isErr())
    print(fs.modifiedMillis(moved).isOk())
    print(fs.size(std.fs.join(root, "missing.txt")).isErr())
    fs.setReadOnly(moved, true)?
    print(fs.isReadOnly(moved))
    fs.setReadOnly(moved, false)?
    print(fs.isReadOnly(moved))
    fs.removeFile(bytesFile)?
    print(fs.exists(bytesFile))
    fs.removeFile(std.fs.join(root, "missing.txt")).isErr()
    print(fs.removeDirAll(root).isOk())
    print(fs.removeDirAll(root).isErr())
    print(fs.exists(root))
    print(args.isEmpty())
    print(args.first())
}}
"#
    )
}

#[test]
fn filesystem_streams_directories_paths_and_errors_match_all_models() {
    let sandbox = temp_dir("fs-program");
    let (directory, file) = source_file("fs-run", &filesystem_source(&sandbox));
    let output = assert_models_agree(&directory, &file, &["first-arg"]);
    for expected in [
        "false\n",
        "true\n",
        "Some(alpha)\n",
        "Some(beta)\n",
        "Some(gamma)\n",
        "None\n",
        "false\n",
        "true\n",
        "true\n",
        "true\n",
        "[0, 1, 127, 255]\n",
        "true\n",
        "true\n",
        "Some(first-arg)\n",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in output:\n{output}"
        );
    }
    assert!(
        output.contains("one\ntwo\nthree\nAB"),
        "streamed content missing:\n{output}"
    );
}

const PATH_SOURCE: &str = r#"fn main() {
    let joined = std.fs.join("a", "b")
    print(joined.endsWith("a") == false)
    print(joined.len() >= 3)
    print(std.fs.fileName("/tmp/archive.tar.gz"))
    print(std.fs.fileStem("/tmp/archive.tar.gz"))
    print(std.fs.extension("/tmp/archive.tar.gz"))
    print(std.fs.fileName("plain"))
    print(std.fs.extension("plain"))
    print(std.fs.parent("/tmp/archive.tar.gz"))
    print(std.fs.parent("plain"))
    print(std.fs.isAbsolute("/tmp"))
    print(std.fs.isAbsolute("relative/path"))
    print(std.fs.normalize("a/./b/../c"))
    print(std.fs.resolve("base/dir", "../other/./file.txt"))
    print(std.fs.components("/a/b/c"))
    print(std.fs.components("a/b"))
    print(std.fs.separator().len() > 0)
    let built = std.fs.join(std.fs.join("root", "src"), "main.morrow")
    print(std.fs.fileName(built))
    print(std.fs.extension(built))
    print(std.fs.parent(built))
}
"#;

#[test]
fn path_helpers_match_all_models() {
    let (directory, file) = source_file("paths", PATH_SOURCE);
    let output = assert_models_agree(&directory, &file, &[]);
    for expected in [
        "Some(archive.tar.gz)\n",
        "Some(archive.tar)\n",
        "Some(gz)\n",
        "Some(plain)\n",
        "None\n",
        "Some(/tmp)\n",
        "true\n",
        "false\n",
        "a/c\n",
        "base/other/file.txt\n",
        "[/, a, b, c]\n",
        "[a, b]\n",
        "Some(main.morrow)\n",
        "Some(morrow)\n",
        "Some(root/src)\n",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in output:\n{output}"
        );
    }
}

const ENV_SOURCE: &str = r#"fn main(env: Env, process: Process, system: System, clock: Clock, args: Args) throws IOError {
    print(env.get("MORROW_HOME").isSome())
    print(env.get("MORROW_DEFINITELY_UNSET_VARIABLE_42"))
    print(env.getOrElse("MORROW_DEFINITELY_UNSET_VARIABLE_42", "fallback"))
    print(env.contains("MORROW_HOME"))
    print(env.contains("MORROW_DEFINITELY_UNSET_VARIABLE_42"))
    let entries = env.entries()
    print(entries.len() > 0)
    print(entries.iter().all(|entry| true))
    print(entries.iter().map(|entry| entry).toList().len() == entries.len())
    print(args.all())
    print(args.isEmpty())
    print(args.contains("alpha"))
    print(args.contains("beta"))
    print(args.first())
    print(args.len())
    print(args.get(1))
    print(process.id() > 0)
    let shell = process.run("/bin/sh", List.of("-c", "printf hello; printf oops >&2; exit 3"))?
    print(shell.exitCode())
    print(shell.success())
    print(shell.stdout())
    print(shell.stderr())
    let ok = process.run("/bin/sh", List.of("-c", "printf fine"))?
    print(ok.exitCode())
    print(ok.success())
    print(ok.stdout())
    print(ok.stderr().isEmpty())
    print(process.run("/definitely/not/a/program", List.of()).isErr())
    print(system.osName().len() > 0)
    print(system.arch().len() > 0)
    print(system.family() == "unix" || system.family() == "windows")
    print(system.pathSeparator().len() > 0)
    print(system.lineSeparator().len() > 0)
    print(system.executablePath().isSome())
    print(system.executablePath().unwrap().len() > 0)
    let cwd = system.currentDir()?
    print(cwd.len() > 0)
    print(system.tempDir().len() > 0)
    print(system.osName() == std.sys.osName())
    print(system.arch() == std.sys.arch())
    print(system.family() == std.sys.family())
    print(system.pathSeparator() == std.sys.pathSeparator())
    print(system.lineSeparator() == std.sys.lineSeparator())
    print(clock.nowSeconds() > 1_600_000_000)
    let first = clock.monotonicMillis()
    print(first >= 0)
    clock.sleep(2)
    print(clock.monotonicMillis() >= first)
    print(clock.nowMillis() > 1_600_000_000_000)
}
"#;

#[cfg(unix)]
#[test]
fn env_process_system_clock_and_args_match_all_models() {
    let (directory, file) = source_file("host-env", ENV_SOURCE);
    let output = assert_models_agree(&directory, &file, &["alpha", "beta"]);
    for expected in [
        "true\nOption.None\nfallback\n",
        "fallback\n",
        "true\n",
        "false\n",
        "3\n",
        "false\n",
        "oops\n",
        "0\n",
        "true\n",
        "fine\n",
        "true\n",
        "true\n",
        "true\n",
        "[alpha, beta]\n",
        "Some(alpha)\n",
        "Some(beta)\n",
    ] {
        assert!(
            output.contains(expected),
            "missing {expected:?} in output:\n{output}"
        );
    }
}

const INTERACTIVE_SOURCE: &str = r#"fn main() {
    print(std.io.ask("name> "))
    print(std.io.readInt("n> "))
    print(std.io.readInt("bad> ").isErr())
    print(std.cli.confirm("continue", true))
    print(std.cli.confirm("delete", false))
    print(std.cli.select("pick", List.of("red", "green", "blue")))
    print(std.cli.select("bad", List.of("only")))
    print(std.io.readLine())
    print("done")
}
"#;

#[test]
fn interactive_prompts_confirm_and_select_read_stdin() {
    let (directory, file) = source_file("interactive", INTERACTIVE_SOURCE);
    let input = "Ada\n41\nnotanint\nmaybe\ny\n\n2\n9\ntail\n";
    let output = morrow_with_stdin(&directory, &["run", file.to_str().unwrap()], input);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let expected = concat!(
        "name> Ada\n",
        "n> Ok(41)\n",
        "bad> true\n",
        "continue [Y/n] Please answer yes or no.\n",
        "continue [Y/n] true\n",
        "delete [y/N] false\n",
        "pick\n  1) red\n  2) green\n  3) blue\n> Some(1)\n",
        "bad\n  1) only\n> Option.None\n",
        "Some(tail)\n",
        "done\n",
    );
    assert_eq!(stdout(&output), expected);
}

#[test]
fn interactivity_diagnostics_report_purity_mutability_and_types() {
    for (source, code) in [
        (
            "fn main() { let it = List.of(1, 2).iter(); print(it.next()) }\n",
            "M020",
        ),
        (
            "fn main() { let p = ArgParser.new(\"x\", \"y\"); p.flag(\"v\", \"\", \"v\") }\n",
            "M020",
        ),
        (
            "fn consume(f: File) throws IOError { f.write(\"x\")? }\nfn main(fs: Fs) throws IOError { let r = fs.openWrite(\"x\")?; consume(r?) }\n",
            "M020",
        ),
        (
            "fn main() { let it: Iterator<Int> = List.of(1).iter(); print(it.collect()) }\n",
            "M020",
        ),
        (
            "fn main() { let x: Iterator = List.of(1).iter() }\n",
            "T008",
        ),
        (
            "fn main() { let x: Iterator<Int, Int> = Iterator.new() }\n",
            "T008",
        ),
        (
            "fn read(env: Env) -> Text? pure { return env.get(\"X\") }\nfn main() { }\n",
            "E010",
        ),
        (
            "fn check(env: Env) -> Bool pure { return env.contains(\"X\") }\nfn main() { }\n",
            "E010",
        ),
        (
            "fn tick(clock: Clock) -> Int pure {\n    clock.sleep(1)\n    return clock.monotonicMillis()\n}\nfn main() { }\n",
            "E010",
        ),
        (
            "fn ask() -> Bool pure { return std.cli.confirm(\"ok\", true) }\nfn main() { }\n",
            "E010",
        ),
        (
            "fn pick() -> Int? pure { return std.cli.select(\"pick\", List.of(\"a\")) }\nfn main() { }\n",
            "E010",
        ),
        (
            "fn run(process: Process) -> Int pure { return process.id() }\nfn main() { }\n",
            "E010",
        ),
        (
            "fn main() { let o: Option<Text> = .Some(\"x\"); print(o.okOr(1)) }\n",
            "T030",
        ),
        (
            "fn main() { print(List.of(\"a\").sum()) }\n",
            "T030",
        ),
        (
            "fn main() { print(List.of(\"a\").iter().sum()) }\n",
            "T030",
        ),
        (
            "fn main() { print(List.of(1).iter().zip(List.of(2))) }\n",
            "T030",
        ),
        (
            "fn main() { print(Regex.new(5)) }\n",
            "T030",
        ),
        (
            "fn main() { print(\"x\".noSuchMethod()) }\n",
            "T032",
        ),
        (
            "fn main() { print(std.data.formatCsv(List.of(1))) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.time.fromParts(\"a\", 1, 1, 0, 0, 0)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.cli.confirm(1, true)) }\n",
            "T030",
        ),
        (
            "fn main() { print(std.cli.table(List.of(1), List.of())) }\n",
            "T030",
        ),
        (
            "fn main() { var p = ArgParser.new(\"x\", \"y\"); p.positional(\"a\", \"b\", 1) }\n",
            "T030",
        ),
    ] {
        let (directory, file) = source_file("diagnostics", source);
        let output = morrow(&directory, &["check", file.to_str().unwrap()]);
        assert!(
            !output.status.success(),
            "{source}: expected {code}, stdout: {}",
            stdout(&output)
        );
        assert!(
            stderr(&output).contains(&format!("error[{code}]")),
            "{source}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn runtime_edge_cases_and_errors_are_clear() {
    let ok_source = r#"fn main() {
    print(Regex.new("(").isErr())
    print(Regex.new("[a-z]+").unwrap().find("abc"))
    print(std.math.wrap(1.0, 0.0, 10.0))
    print(std.data.parseCsvWith("a;b", ";").unwrap())
    print(std.data.parseCsvWith("a", "||").isErr())
    print("abc".repeat(0))
    print(List.of(1, 2, 3).windowed(0).len() >= 0)
}
"#;
    // windowed(0) panics before `.len()`, so keep it in a separate negative case.
    let ok_source = ok_source.replace(
        "    print(List.of(1, 2, 3).windowed(0).len() >= 0)\n",
        "    print(List.of(1, 2, 3).windowed(4))\n",
    );
    let (directory, file) = source_file("runtime-ok", &ok_source);
    let output = morrow(&directory, &["run", file.to_str().unwrap()]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("true\nSome(abc)\n"),
        "{}",
        stdout(&output)
    );

    for (source, message) in [
        (
            "fn main() { print(Regex.new(\"(\").unwrap()) }\n",
            "Result.unwrap",
        ),
        (
            "fn main() { let o: Option<Int> = .None; print(o.expect(\"missing value\")) }\n",
            "missing value",
        ),
        (
            "fn main() { print(\"a\".repeat(-1)) }\n",
            "Text.repeat needs a non-negative count",
        ),
        (
            "fn main() { print(List.of(1).iter().take(-1)) }\n",
            "Iterator.take needs a non-negative count",
        ),
        (
            "fn main() { print(List.of(1).chunked(0)) }\n",
            "List.chunked size must be positive",
        ),
        (
            "fn main() { print(std.math.wrap(1.0, 2.0, 1.0)) }\n",
            "std.math.wrap needs max greater than min",
        ),
        (
            "fn main() { print(std.math.roundTo(1.0, 100)) }\n",
            "std.math.roundTo needs between -15 and 15 digits",
        ),
        (
            "fn main() { print(std.math.approxEqual(1.0, 2.0, -1.0)) }\n",
            "std.math.approxEqual needs a non-negative epsilon",
        ),
        (
            "fn main(fs: Fs) throws IOError { print(Regex.new(\"(\").unwrap()) }\n",
            "Result.unwrap",
        ),
    ] {
        let (directory, file) = source_file("runtime-err", source);
        let output = morrow(&directory, &["run", file.to_str().unwrap()]);
        assert_eq!(
            output.status.code(),
            Some(101),
            "{source}: stdout {} stderr {}",
            stdout(&output),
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
fn native_backend_lowers_new_stdlib_features() {
    for source in [
        "fn main() { print(\"abc\".byteLen()) }\n",
        "fn main() { let x: Regex = Regex.new(\"[a-z]\").unwrap(); print(x.isMatch(\"a\")) }\n",
        "fn main() { print(List.of(1, 2).iter().count()) }\n",
        "fn main() { print(Iterator.of(1, 2).toList()) }\n",
        "fn main() { var p = ArgParser.new(\"x\", \"y\"); p.flag(\"v\", \"\", \"v\"); print(p.help()) }\n",
        "fn main() { print(std.data.parseCsv(\"a,b\").isOk()) }\n",
        "fn main() { print(std.time.formatIso(0)) }\n",
        "fn main() { print(std.cli.bold(\"hi\")) }\n",
        "fn main() { print(std.fs.join(\"a\", \"b\")) }\n",
        "fn main() { print(std.collections.unique(List.of(1, 1))) }\n",
        "fn main() { print(std.math.roundTo(1.25, 1)) }\n",
        "fn main() { print(std.core.compare(1, 2)) }\n",
        "fn main() { print(\"hi\".iter().map(|c| c.toUpper()).collect()) }\n",
        "fn main() { print(5.min(2)) }\n",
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
