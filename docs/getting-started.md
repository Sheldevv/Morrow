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

## Five ways to run one program

The same source works in five execution models:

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

# 5. Fuse with prebuilt MorrowVM runtimes for one or more targets.
./target/debug/morrow build --fused --target linux-x86_64 examples/hello.morrow -o /tmp/hello-linux
./target/debug/morrow build --fused --target all examples/hello.morrow -o /tmp/dist

# 6. True VM-fused mode: prebuilt runtime + embedded MPK, no C compiler.
./target/debug/morrow build --fused-vm --target linux-x86_64 examples/hello.morrow -o /tmp/hello-vm
./target/debug/morrow build --fused-vm --target all examples/hello.morrow -o /tmp/dist-vm
```

The native backend covers a documented core of the language. It refuses other
constructs with error `N001` and writes no executable. The fused model runs the
whole language.

A native executable is small. A legacy host-fused executable contains the
compiler's VM host; the build removes debug symbols from the host before it
adds the program payload and reports the total size.

With `--fused --target NAME`, the compiler compiles the program to one MPK
bytecode image and obtains the matching official `morrowvm-*` runtime for the
target. It uses GitHub release metadata (tag `v0.6.3` by default), verifies the
archive checksum when the release publishes one, extracts it safely, caches it
under the Morrow cache, and fuses the runtime with the image. The five targets
are `linux-x86_64`, `linux-aarch64`, `macos-x86_64`, `macos-aarch64` and
`windows-x86_64`; `--target all` builds all five. Multi-target builds write
`dist/<target>/<app>` (`<app>.exe` on Windows) unless `-o DIR` is given. Pure
Morrow packaging does not need a C compiler and the target does not need Morrow
or MorrowVM installed. Use `--offline` or `--no-download` to control network
access. See [cli.md](cli.md#prebuilt-morrowvm-targets-and-fused-builds).

`morrow build --fused-vm` is the compiler-independent VM-fusion mode. It
always combines a prebuilt target runtime with the embedded MPK payload, prints
that fact and never invokes any C compiler or SDK. Pure-Morrow programs work
for all five targets. C-library applications also work when each dependency
ships a prebuilt target shared library under `native/<platform>/`: the library
and a C ABI manifest are embedded, extracted by the runtime to a private temp
directory and loaded with the OS loader, with calls dispatched through the
runtime FFI. A missing or static-only target library fails clearly and never
falls back to native compilation. See
[cli.md](cli.md#true-vm-fused-builds---fused-vm) for supported C ABI types,
limits, offline builds and runtime compatibility.

Do not run `strip` or `upx` on a finished fused program. Those tools rebuild
the file from its sections and delete the payload. The build strips debug
symbols from the host before adding the payload where supported; it does not
strip foreign-target runtimes. A program whose payload was removed reports the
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
