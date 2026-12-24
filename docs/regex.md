# Regular expressions (`Regex` and `std.text`)

Morrow includes a dependency-free regular-expression engine. `Regex.new`
compiles a pattern and returns `Result<Regex, ParseError>`; compiled values are
reused by their methods. `std.text.regex*` functions compile on each call and
return `Result` values instead of panicking on an invalid pattern.

```morrow
fn main() {
    let pattern = Regex.new("([0-9]\\{4\\})-([0-9]\\{2\\})-([0-9]\\{2\\})").unwrap()
    print(pattern.isMatch("on 2026-12-23"))
    print(pattern.find("on 2026-12-23"))
    print(pattern.replace("date: 2026-12-23", "$2/$3/$1"))
    print(std.text.regexFindAll("a1 b22", "[0-9]+").unwrap())
}
```

In a Morrow text literal, write a regex brace quantifier as `\{4\}` (the braces
must be escaped for text interpolation).

## Supported syntax

- literals, `.` (any character except newline), `^` and `$` anchors
- character classes `[abc]`, `[^a-z]`, ranges and `\d \D \w \W \s \S`
- escapes `\n \r \t` and escaped metacharacters
- groups `( ... )` with captures, non-capturing `(?: ... )`, alternation `|`
- greedy and lazy quantifiers `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}` with `?`
- bounded backtracking and repetition limits so pathological patterns fail
  safely instead of hanging

Unicode text is matched by scalar value. Invalid syntax, reversed ranges and
counts above the engine limit return `ParseError.Invalid` with a message.

## Methods on `Regex`

| Method | Result | Behavior |
|---|---|---|
| `pattern()` | `Text` | The compiled pattern source text |
| `groupCount()` | `Int` | Number of capturing groups |
| `isMatch(text)` | `Bool` | True when the pattern matches anywhere |
| `find(text)` | `Option<Text>` | First matching substring |
| `findIndex(text)` | `Option<Int>` | Character index of the first match |
| `findAll(text)` | `List<Text>` | All non-overlapping matches |
| `replace(text, replacement)` | `Text` | Replace every match; `$1`, `$2`, ... expand captures |
| `split(text)` | `List<Text>` | Text between matches |

## `std.text` helpers

| Function | Result |
|---|---|
| `std.text.regexIsValid(pattern)` | `Bool` |
| `std.text.regexMatch(text, pattern)` | `Result<Bool, ParseError>` |
| `std.text.regexFind(text, pattern)` | `Result<Text?, ParseError>` |
| `std.text.regexFindIndex(text, pattern)` | `Result<Int?, ParseError>` |
| `std.text.regexFindAll(text, pattern)` | `Result<Text[], ParseError>` |
| `std.text.regexReplace(text, pattern, replacement)` | `Result<Text, ParseError>` |
| `std.text.regexSplit(text, pattern)` | `Result<Text[], ParseError>` |

The engine is implemented in `crates/morrow-interpreter/src/regex_engine.rs`
and has no host dependency. It is available in the interpreter, bytecode VM,
standalone VM, fused builds and WebAssembly. Native builds refuse `Regex` and
the regex functions with `N001`. See [examples/regex.morrow](../examples/regex.morrow).
