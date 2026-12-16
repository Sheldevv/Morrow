# Getting started

## Requirements

- A stable Rust toolchain. The repository pins one in `rust-toolchain.toml`.
- A C11 compiler (`cc`, `gcc` or `clang`) for native builds. You do not need
  one to interpret programs or to build bytecode.

## Build the compiler

From the repository root:

```bash
cargo build
```

The binary is `target/debug/morrow`. The examples below use that path.

## Your first program

[examples/hello.morrow](../examples/hello.morrow) contains:

```morrow
fn main() {
    print("Hello from Morrow!")
}
```

Run it:

```bash
./target/debug/morrow run examples/hello.morrow
```

```text
Hello from Morrow!
```

`morrow run` reads the source, checks it and interprets it. It is the semantic
reference for the other execution models.

## Read input

[examples/io.morrow](../examples/io.morrow) reads a line with `std.io`:

```morrow
use std.io

fn main() {
    write("What's your name? ")
    let name: Text = readLine() ?? "world"
    print("Hello, {name}!")
}
```

`input("What's your name? ")` is the shorter Python-style form: it prints the
prompt, waits for one line and returns its text. Pipe input to try it without a
terminal:

```bash
printf 'Ada\n' | ./target/debug/morrow run examples/io.morrow
```

See [io.md](io.md) for every `std.io` function and the `Stdin`, `Stdout` and
`Stderr` capabilities.

## Run a program that does real work

[examples/wordcount.morrow](../examples/wordcount.morrow) reads a file through
the `Fs` capability, counts words and prints the result:

```bash
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow run examples/args.morrow alpha beta
```

Program arguments go after the file name.

## Run the tests in a program

Functions marked `@test` run with `morrow test`:

```bash
./target/debug/morrow test examples/tests.morrow
```

```text
running 2 test(s)
test addWorks ... ok
test addHandlesNegatives ... ok
2 passed
```

## Four ways to run one program

The same source works in four execution models:

```bash
# 1. Interpret the source.
./target/debug/morrow run examples/models.morrow

# 2. Compile a native executable (C11 backend).
./target/debug/morrow build examples/hello.morrow -O2 -o /tmp/hello
/tmp/hello

# 3. Build a portable bytecode image and run it in the VM.
./target/debug/morrow build --bytecode examples/hello.morrow -o /tmp/hello.mbc
./target/debug/morrow vm /tmp/hello.mbc

# 4. Fuse the VM and the image into one file.
./target/debug/morrow build --fused examples/hello.morrow -o /tmp/hello-fused
/tmp/hello-fused
```

The native backend covers a documented core of the language. It refuses other
constructs with error `N001` and writes no executable. The fused model runs the
whole language.

A native executable is small. A fused executable contains the compiler's VM
host, so it is about 7 MiB from a debug compiler and about 3 MiB from a release
compiler. The build removes debug symbols from the host before it adds the
program payload.

Do not run `strip` or `upx` on a fused program. Those tools rebuild the file
from its ELF sections and delete the payload. The program then reports the
missing payload and exits 1. This is covered in
[the troubleshooting guide](troubleshooting.md#a-fused-program-reports-no-morrow-payload).

## Create a project

```bash
./target/debug/morrow new hello
cd hello
../target/debug/morrow run
```

`morrow new` accepts a kind:

```bash
morrow new hello                 # application
morrow new geometry --lib        # Morrow library
morrow new morrowmath --native-library  # C library
morrow new wasm --toolchain      # CLI plugin
```

The `--lib` project runs `morrow package`, not `morrow run`, because a library
has no `main`.

## Next steps

- [Command reference](cli.md) for every command.
- [Libraries and packages](libraries.md) for library projects and `.mpk`
  packages.
- [Learn](../learn/README.md) if you are new to programming: short lessons from zero.
- [Example programs](../examples/README.md) for a guide to the language.
- [spec/19](../spec/19-learning.md) for a teaching order.
