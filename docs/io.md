# Input and output (`std.io`)

Morrow programs use `std.io` for standard input, standard output and standard
error. The common helpers are predeclared, so they work with or without
`use std.io`; the qualified forms such as `std.io.input(...)` also work.

## Read a line, the Python way

```morrow
use std.io

fn main() {
    let name: Text = input("What's your name? ")
    print("Hello, {name}!")
}
```

`input` writes the prompt to stdout without a newline, flushes it, reads one
line from stdin, and strips the line ending (`\n` or `\r\n`). It does not trim
spaces. At end of input it panics with `input: unexpected end of input` and exit
code 101. The prompt argument is optional.

Run it in a terminal, or pipe input to it:

```bash
printf 'Ada\n' | ./target/debug/morrow run greeting.morrow
```

```text
What's your name? Hello, Ada!
```

## Standard input functions

| Function | Result | Behaviour |
|---|---|---|
| `input(prompt: Text = "") -> Text` | one line | Writes `prompt`, flushes stdout, reads a line and strips its line ending; panics at end of input |
| `readLine() -> Text?` | one line or `.None` | Flushes pending output, then reads a line; `.None` at end of input |
| `readAll() -> Text` | remaining text | Flushes pending output, then reads all remaining stdin; empty text at end of input |

```morrow
use std.io

fn main() {
    write("Name: ")
    match readLine() {
        .Some(name) => print("Hello, {name}!"),
        .None => print("Hello, world!"),
    }
}
```

`write` prints its value without a newline. `print`, `println`, `writeln` and `writeLine`
print a value with a newline. `eprint` prints a value to stderr without a
newline; `eprintln` adds a newline. `flush` flushes buffered output. All of
these accept any displayable value, and all of them can be called with a
`std.io.` prefix.

## Stream capabilities

`main` can also request the three stream capabilities explicitly. This is the
same I/O, with the authority visible in the signature:

```morrow
use std.io

fn main(stdin: Stdin, stdout: Stdout, stderr: Stderr) {
    stdout.write("Name: ")
    let name: Text = stdin.readLine() ?? "world"
    stdout.writeLine("Hello, {name}!")
    stderr.writeLine("greeting written")
}
```

| Capability | Method | Result |
|---|---|---|
| `Stdin` | `readLine()` | `Text?`; `.None` at end of input |
| `Stdin` | `readAll()` | `Text`; all remaining text |
| `Stdin` | `readText()` | `Result<Text, IOError>`; all remaining text or an I/O error |
| `Stdout` | `write(value)` | writes without a newline |
| `Stdout` | `writeLine(value)` | writes with a newline |
| `Stdout` | `flush()` | flushes buffered output |
| `Stderr` | `write(value)`, `writeLine(value)`, `flush()` | the same on standard error |

The free functions `input`, `readLine`, `readAll`, `write`, `print`, `println`,
`writeln`, `writeLine`, `eprint`, `eprintln` and `flush` are the shortest way to do ordinary
console I/O. They share the same stdin and output buffers as the capabilities.
A user-declared function with the same name shadows the free builtin; for
example, a game can define its own `fn input()` and call `std.io.input(...)`
explicitly if it also needs console input. The stream capabilities work in the
interpreter, bytecode VM and fused executables. The native C backend refuses
`std.io` input and formatted output with `N001`; use the interpreter, bytecode
VM or a fused executable.

## Tests, the playground and errors

- `morrow test` runs every `@test` function with empty stdin, so avoid calling
  `input` in a test.
- In the website playground, the **Standard input** box supplies stdin to the
  bytecode VM and interpreter. With an empty box, `readAll` returns `""` and
  `readLine` returns `.None`.
- Prompt output is flushed before a read on a terminal or pipe, so interactive
  prompts appear before the program waits for input.
- Read failures and invalid UTF-8 make `input`, `readLine` and `readAll` panic
  with a clear message. `Stdin.readText` reports the failure as an `IOError`
  instead.
- Input and output are not allowed in `pure` functions (`E010`).

## Interactive input helpers

`std.io.ask(prompt)` prints a prompt and reads one line. `std.io.readInt(prompt)`
reads a line and parses an integer, returning `Result<Int, ParseError>` so
invalid input is handled without a panic. Prompts flush output before reading.
`std.cli.confirm(question, defaultYes)` performs a yes/no prompt that re-asks
after invalid input and uses the default for an empty line;
`std.cli.select(title, options)` displays a numbered menu and returns
`Option<Int>` with a zero-based index (`.None` at end of input). These
functions are not pure (`E010`). See [cli-apps.md](cli-apps.md).
