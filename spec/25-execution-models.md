# 25 — Execution models

Status: **normative** for the bytecode container, compatibility rules and the
observable semantics of the five models. Native coverage is marked as a
**current implementation limit**, not as language design.

Morrow programs are executed in five ways. All five share one front end and one
semantic reference. Choosing a model changes how a program is delivered, not
what it means.

| # | Model | Best for | Distribution |
|---|---|---|---|
| 1 | Interpreter | development, scripting, learning, tests | source file |
| 2 | Native | fast start, small binaries, systems work | machine-code executable |
| 3 | Bytecode + VM | portable artifacts, tooling, embedded hosting | `.mbc` image |
| 4 | Fused VM + image | one-file applications with assets | self-contained executable |
| 5 | True VM-fused + MPK | compiler-free distribution across five targets, packaged C shared libraries | self-contained runtime + MPK executable |

## 25.1 One front end

Every model parses and type-checks the same source with the same crates. No
backend re-parses, re-resolves names or re-checks types. A program with an error
never reaches any execution engine.

**X-1.** Diagnostics are identical across models. A compile error from
`morrow run`, `morrow build` or `morrow build --bytecode` MUST have the same
code, span and message for the same source.

**X-2.** The interpreter is the semantic reference. When another model differs,
the difference is a bug in that model unless this chapter states a limit.

**X-3.** Model-specific limits (native core coverage, file size, startup cost)
MUST be reported as errors or documented, never hidden behind different
behaviour.

## 25.2 Interpreter

`morrow run FILE [ARGS...]` evaluates the checked tree directly. It is the
fastest edit–run loop and the engine used by `morrow test`, `morrow doc` and
`morrow audit`. Arguments after the file are passed to `main(args: Args)`; `--`
is optional and accepted for compatibility with older scripts.

The interpreter copies values eagerly, writes `mut` parameters back to the
caller's place, and enforces the shared runtime limits (50 million steps, 512
nested calls, ten-million-element ranges).

## 25.3 Bytecode images

A bytecode image is the portable form of a checked program. The extension is
`.mbc`.

### Container

```text
offset  size  field
0       8     magic "MORROWBC"
8       2     major version, little endian
10      2     minor version, little endian
12      4     flags (bit 0: assets present)
16      8     FNV-1a checksum of the payload
24      8     payload length in bytes
32      n     payload
```

The payload is a fixed-width little-endian encoding of:

- the checked program (items, statements, expressions, patterns, spans);
- the expression type table keyed by source offset;
- the source display name and source length;
- zero or more assets (name and bytes).

**X-4.** A loader MUST reject a wrong magic, a truncated header or payload, a
checksum mismatch, a payload above 256 MiB, more than 4096 assets, an asset
above 64 MiB, and an asset name that is absolute, empty, contains `..` or
contains a NUL byte. It MUST NOT panic on malformed input.

**X-5.** Version policy: the major version MUST match the VM exactly. A minor
version less than or equal to the VM's is accepted; a newer minor version is
rejected. Changing the meaning of an existing field requires a major version.
Adding an optional flag or an ignored trailing section requires a minor version.
The payload is the encoded checked tree, not a fixed-width instruction set, so a
change to the encoded node schema also requires a version bump. The container
is stable; the node schema is versioned with it and is not a frozen ABI.

**X-6.** Validation also rejects duplicate top-level function names and a type
table entry whose offset lies past the end of the source. A module without `main` is valid (a test-only
file), but running it reports the missing entry point like the interpreter.

**X-7.** Images are deterministic: encoding the same checked program with the
same display name and asset list produces byte-identical output. No timestamps
or hash-map iteration order are encoded; the type table is sorted.

### Structured bytecode

In v0.3 the payload is a **structured** bytecode: one typed instruction tree per
function. It is not fixed-width stack or register code. This is a deliberate
implementation choice (D27): the VM and interpreter share one evaluator, so
their semantics cannot drift while the language is young, and all language
features (records, enums, closures, JSON, errors) run in the VM on day one.

A future fixed-width lowering will keep this container and version policy. It
must be verified before execution and must pass the same conformance suite.

**X-7a.** Assignment semantics are shared across the interpreter, temporary
bytecode, standalone `.mbc`/`.mpk`, `--fused` and `--fused-vm` execution:
mutable locals, top-level/module globals, struct and nested fields, list/array
indexes, `Text` and `Int` map keys, `mut` parameter and `for mut` writebacks,
and compound assignments must behave identically. The target place is resolved
before the right-hand side, and index expressions run once. Uppercase-rooted
dotted places such as `CONFIG.gravity` resolve the variable before module
lookup, including as assignment targets. Invalid targets are rejected during
checking instead of panicking at runtime (`T020` for `Json` field/index
assignment, `M020` for assignment to a read-only closure capture); if the
runtime still rejects a target it reports the target expression, root,
declared type, function and source byte span.

**X-7b.** Type defaults and name resolution are shared across those execution
models: uninitialized typed variables use their type's default value,
including struct field defaults, nested structs, aliases, distinct types and
`init` blocks; a current-program enum or struct name shadows a same-named
project module; a user function shadows a same-named free builtin while the
qualified form still calls the builtin; and a recorded `Number` to `Int`
conversion truncates a float toward zero in calls and FFI arguments.

## 25.4 The Morrow VM

`morrow vm IMAGE|PACKAGE [ARGS...]` loads, validates and executes an image. A
`.mpk` package is verified and its `bytecode/main.mbc` entry is executed. It does not
read source text, does not repeat type checking, and does not need the compiler's
front end at run time.

- The VM is a library (`morrow-vm`) and a CLI subcommand. Fused executables use
  the same library.
- Resource limits are the runtime's: 50 million evaluation steps, 512 nested
  calls, ten-million-element ranges. These protect a host from a runaway
  program; they are not part of the language.
- The VM does not yet interpret hostile bytecode as a security boundary. It
  validates structure and integrity, and capability rules still apply, but an
  image is expected to come from a trusted build. See 25.8.

## 25.5 Native compilation

`morrow build FILE` produces a standalone executable with no Morrow runtime
installed. The backend emits C11 and drives a C compiler; the compiler performs
instruction selection, register allocation and optimisation.

**Why C is acceptable here.** A C compiler exists for nearly every target, is
well audited, and removes the need for an instruction selector per
architecture. The trade is explicit: code quality and target availability follow
the C toolchain, and the generated program depends on its ABI. The specification
does not require LLVM or Cranelift; it requires semantics and honest reporting.
The next backend (Cranelift) must meet the same conformance tests.

### Targets

A target is a declarative record: name, triple, architecture, operating system,
and a note. `morrow target list` prints the table and whether a compiler is
found. Targets in this version: `x86_64-linux-gnu`, `x86_64-linux-musl`,
`aarch64-linux-gnu`, `aarch64-linux-musl`, `x86_64-windows-gnu`,
`aarch64-windows-gnu`, `x86_64-macos`, `aarch64-macos`,
`riscv64-linux-gnu`, and `host`.

Compiler lookup order:

1. `--cc PATH`;
2. `MORROW_CC_<TARGET>` (for example `MORROW_CC_AARCH64_LINUX_GNU`);
3. `<triple>-gcc`;
4. `clang --target=<triple>`;
5. `cc`, `gcc` or `clang` for the host.

**X-8.** A missing cross compiler MUST fail with a message that names the target
and the environment variable. It MUST NOT silently build for the host.

### Optimisation

`-O0`, `-O1`, `-O2`, `-O3`, `-Os`, `-Oz` map to the C compiler. The default is
`-O0`; `--release` selects `-O2` unless a level is given. The chosen level is
printed in the build summary.

### Coverage and refusal

Native coverage is an implementation tier, not a separate language. The current
tier implements: `Int`, `Float`, `Bool`, `Text`, `Number`, `Unit`, functions
and recursion, literal constants, globals, bindings, assignment, checked
arithmetic, comparison, logic, bit operations, casts, `if`/`else` values,
`while`, `loop`, range/list `for`, `for mut`, `break`, `continue`, `return`,
`defer`, `print`, `eprintln`, `panic`, `assert` and interpolation with format
specifiers; records/struct literals and structural record mapping, tuples,
destructuring `let`, unit enums, struct/tuple/list/Option equality, `extend`
methods, `view` parameters, `mut self` methods, closures with read-only
captures, generic `List<T>` with the documented helper methods and
`List.new`/`List.of`, `Option<T>` with `??`, the documented Option methods and
`match`, the documented `Text` methods, and multi-file project functions and
constants.

Remaining gaps are refused with `N001` and a pointer to `morrow build --fused`:
payload enums, `Result` and throws, default/variadic parameters, generic
functions/methods and type arguments, classes and constructors, `Map`/`Set`/
`Queue`/`Stack`/`Deque`/`TextBuilder`/`Iterator`, `Json`, regex, `std.data`,
`std.text` codec helpers, filesystem/IO/sys/time/CLI/collections namespace
functions, `main` capabilities, `Char`/`Bytes`, FFI, non-strict leniency and
contracts. Refusal is a correctness feature: compiling a feature with guessed
semantics would violate X-3. The exact current matrix, counts and diagnostic
list are maintained in `docs/backends.md` and generated by
`tools/conformance.py --write-inventory`.

**X-9.** In the covered core, observable behaviour MUST match the interpreter:
checked overflow and division-by-zero panic with exit code 101, `print` writes
the same bytes (including embedded NUL bytes), integer division truncates toward
zero, and ranges are half-open or closed as written. The shared checker permits
no implicit numeric conversion under the default `strict` profile, and the
native tier refuses non-strict leniency with `N001`; it must not convert
operands, arguments or annotated bindings on its own. Float text follows the interpreter's rule: a whole value
is printed with one fixed decimal (the exact binary value), any other value
uses the shortest decimal that round-trips, expanded to plain notation without
an exponent, and a precision interpolation such as `{value:.3}` uses fixed
precision formatting. List/struct/Option equality, string methods, closures
and control flow must match; the four-model conformance harness
(`tools/conformance.py`) is the executable check for this requirement.

**X-9a.** A native limitation outside the covered core MUST report `N001` for
the whole build before writing an executable. Feature conformance tests may
declare an expected native `N001` only when the limitation is documented in
`docs/backends.md`; unexpected success or a different failure is a test
failure. Known non-`N001` native limits (currently ASCII-only `Text` case
mapping and process-lifetime allocation) MUST be documented and are not
permitted to be claimed as parity.

**X-10.** The native runtime allocates text for the process lifetime. This is a
documented memory policy for the current tier, not a language guarantee. A
long-running native program should keep its text churn small until the region
runtime lands.

## 25.6 Fused executables

`morrow build --fused FILE` writes the running VM host (`morrow`) plus the
bytecode image and a footer:

```text
VM executable bytes
payload bytes
u64 payload length
u64 FNV-1a checksum of the payload
u64 base offset of the payload
16-byte magic "MORROW-FUSED-1\0\0"
```

**X-11.** On startup, the host MUST check the footer magic and checksum. If both
match, it MUST execute the payload and MUST pass its own command-line arguments
to the program. If the executable carries the fused-host marker but no valid
footer, it MUST report that the payload is missing and exit 1. In every other
case it MUST behave as the normal compiler CLI.

**X-12.** The fused payload MUST be the same image and the same VM as model 3.
A fused program and `morrow vm image.mbc` MUST produce identical output.

**X-13.** `--asset FILE` and `--assets DIR` MUST embed resources into the image.
The program reaches them only through the read-only `Assets` capability:
`exists(name)`, `readText(name)` and `entries()`. Asset names are relative,
normalised with `/`, and rejected if they escape their root. `Assets` has no
filesystem access.

**X-14.** The output is a normal executable: trailing data is ignored by ELF, PE
and Mach-O loaders. A build MUST remove the host's debug information before it
appends the payload; stripping a finished program removes the payload, and the
program then reports the loss (X-11). The format is not a signature and does not
resist tampering. macOS code signing must be applied after the payload is
appended.

Startup cost is the host's process start plus one footer check; the entire
executable is not read unless a payload is present.

### Prebuilt runtimes and multi-target fused builds

`morrow build --fused --target NAME [FILE]` builds the same fused executable
from a prebuilt MorrowVM runtime instead of the running compiler. `NAME` is a
support target ID from the table below; `--target` is repeatable and
`--target all` selects all five official targets. The source compiles once to
an MPK bytecode image, and each target receives that image fused with the
matching runtime.

| Target ID | Runtime archive | Executable |
|---|---|---|
| `linux-x86_64` | `morrowvm-linux-x86_64.tar.gz` | `morrowvm` |
| `linux-aarch64` | `morrowvm-linux-aarch64.tar.gz` | `morrowvm` |
| `macos-x86_64` | `morrowvm-macos-x86_64.tar.gz` | `morrowvm` |
| `macos-aarch64` | `morrowvm-macos-aarch64.tar.gz` | `morrowvm` |
| `windows-x86_64` | `morrowvm-windows-x86_64.zip` | `morrowvm.exe` |

**X-18.** All requested targets MUST be parsed and validated before source
loading, bytecode compilation or network access. Unknown targets and mixed
runtime/native target lists MUST fail with a usage error. A failed target MUST
report the target and error while other requested targets continue; the
command exits 1 when any target fails.

**X-19.** A targeted build MUST obtain the exact `morrowvm-*` asset for each
selected target from release metadata (default tag `v<compiler version>`),
verify its SHA-256 against release `SHA256SUMS`, `release-metadata.json` or
asset `digest` metadata when published, and cache only fully validated archives
and extracted trees atomically under `<cache>/runtimes/<tag>/<target>/`. A
checksum or archive failure MUST NOT leave a valid cache entry. Offline and
no-download modes MUST use only valid cached runtimes. Extraction MUST reject
absolute paths, `..` traversal, links, unsupported entry types, bad
checksums/CRC values and excessive size or entry counts.

**X-20.** A runtime MUST contain the `MORROW-FUSE-IDLE` marker. Fusing MUST
validate that the MPK payload decodes, reject an already-fused runtime, rewrite
the marker to `MORROW-FUSE-HOST` in the output copy, and MUST NOT execute a
runtime during packaging. Only a host-target runtime may be stripped before the
payload is appended; a foreign runtime MUST NOT be stripped or substituted with
a host runtime. The resulting binary uses the same footer format as X-11
through X-14 and is published as `dist/<target>/<app>[.exe]` by default, or
`<output-root>/<target>/<app>[.exe]` for multiple targets with `-o DIR`.

**X-21.** Pure-Morrow targeted fusion MUST NOT invoke a C compiler. An
application that imports a packaged C library is a native build: `--fused`
without explicit targets keeps the legacy native standalone fallback; with
explicit runtime targets, each target maps to the native backend, selects only
the dependency's matching `native/<platform>/` library, and reports that the
output is not VM-fused. A target with no matching packaged library MUST fail
with an error that names the checked directories and MUST NOT link another
platform's archive or silently build for the host. A missing cross compiler
MUST be reported as a native backend error. A packaged shared library MAY be
used when the static archive fails to link; shared libraries copied beside the
executable MUST remain usable through the target run path and, on Linux, its
SONAME alias.

**X-22.** The conformance suite MUST cover per-target C-library selection for
directories and `.mpk` packages, including all five official targets, and MUST
verify that each target receives only its own packaged library and that a
missing target library is an error.

## 25.7 True VM-fused executables

`morrow build --fused-vm [FILE]` is the distinct LÖVE-style model:
`prebuilt target MorrowVM executable + compiled MPK payload = standalone
executable`. It is an additional mode; `--fused`, native and bytecode behavior
are unchanged.

**X-23.** A `--fused-vm` build MUST use a prebuilt `morrowvm-*` runtime for the
requested target and MUST NOT invoke `cc`, `gcc`, `clang`, MinGW, Xcode, a
target sysroot or any native application compiler. `--cc` and `--emit-c` MUST
be rejected in this mode. The build output MUST state that it used a prebuilt
MorrowVM runtime and an embedded MPK payload and that no native compiler was
used. No target, repeated `--target NAME` and `--target all` select the host
runtime target, named runtime targets or all five official targets.

**X-24.** Runtime selection, release metadata, SHA-256 verification, safe
extraction and cache layout are the same as X-19. In addition, a `--fused-vm`
runtime MUST contain `MORROW-VMFUSE-1\0` (v0.6.2 or newer). A runtime without
this marker MUST be rejected with a clear compatibility error that names the
missing marker and a compatible runtime/tag; it MUST NOT be silently treated as
a VM-fused runtime. The payload is the standard versioned MPK image and
`MORROW-FUSED-1\0\0` footer; the runtime validates image version/compatibility
and checksum before executing it.

**X-25.** Assets and embedded native libraries MUST be extracted at runtime to
a private temporary directory (mode 0700, unique per process attempt), and that
directory MUST be removed and handles closed when execution ends. The
executable MUST work after the source project is moved or deleted, MUST NOT
need an external `.mpk` or an installed compiler/VM, and MUST preserve
relative embedded asset paths (for example `--assets assets/` embeds
`assets/bird.png`). Relative asset paths passed to C functions MUST resolve to
the extracted copies.

**X-26.** For a C-library application, the build MUST select the dependency's
matching `native/<platform>/` shared library (`.so`, `.dylib`, `.dll`) for the
requested target, embed it under the reserved `__morrow_native/` namespace with
a version 2 C ABI manifest recording the target and struct layouts derived
from the package headers, and load it at runtime with the OS dynamic loader.
The interpreted program MUST call the declared C symbols with target ABI
conventions and target-resolved struct layouts. A static-only package or
missing target directory MUST fail with a clear error naming the checked paths
and MUST NOT fall back to native compilation, link another platform's library,
or silently emit a native executable.

**X-27.** The runtime FFI MUST support scalar integer widths and signedness,
`float`/`double`, `_Bool`, `char`, C strings (`char *`, `const char *`) as input
and return, `char **` lists, integer array/pointer inputs, `void *` opaque
handles, enum values as 32-bit integers, C structs passed and returned by value
(including nested structs, fixed arrays, character arrays and typedef aliases),
struct pointers (single structs, lists/arrays of structs or `Int` handles for
arguments; `Int` handles for pointer returns), and struct field access through
imported struct types and aliases. Argument marshalling, return conversion and
struct layout MUST cover x86_64 System V, Windows x64 and AArch64. In
particular, the Windows x64 runtime stub MUST consume positional argument
registers/stack slots (`rcx`/`rdx`/`r8`/`r9` plus stack) and hidden return
pointer in `rcx`, pass 1/2/4/8-byte aggregates by value and larger aggregates by
pointer, and MUST NOT interpret incoming arguments with SysV register order;
the same rule applies to AArch64 HFA/x-register/`x8` and x86_64
INTEGER/SSE/`rdi` `sret` dispatch. Temporary strings, arrays and copies MUST
stay valid for the call and returned values MUST be copied into Morrow values.
Unsupported constructs (unions, bitfields, complex numbers, unresolved
layouts, callbacks/function pointers, variadic functions, mutable array
write-back and ownership transfer) MUST be reported as explicit call-time
errors naming the function or argument, not guessed. A shared library's own
system dependencies are the target machine's responsibility.

**X-28.** Tests MUST cover runtime selection/download/checksum/cache, marker
and MPK compatibility, asset extraction and cleanup, native packaging/loading,
struct argument and return marshalling, struct/opaque pointer handling, target
ABI layout/alignment/padding (including Windows `long`), explicit unsupported
construct errors, Windows runtime startup/target assembly, missing runtime and
missing/static-only library errors, offline builds, cross-target assembly
without a compiler, and real end-to-end execution on the host. The suite MUST
distinguish assembled foreign targets from executed ones and MUST NOT claim a
foreign platform was executed without a test on that platform.

## 25.8 Conformance

**X-15.** Shared-core programs MUST produce byte-identical stdout under the
interpreter, the VM, a fused executable and the native backend. The repository
tests this with `examples/models.morrow` and differential tests for `hello`,
`fizzbuzz`, `functions`, floats, checked arithmetic, loop shadowing and NUL
text.

**X-16.** Every runnable example MUST produce its recorded output under the VM.
The test suite builds each image and compares exact stdout.

**X-17.** Arguments are part of the contract: `morrow run file a b`,
`morrow vm image a b` and a fused executable run as `app a b` MUST present the
same `Args` values.

Divergence is a release blocker for the affected model. Native refusal is not a
divergence; it is a documented coverage boundary.

## 25.9 Security and sandboxing

- Capabilities are unchanged across models. `Fs`, `Args`, `Clock`, `Rng`, `Net`,
  `Dyn`, `Gpu`, `Process` and `Assets` can only arrive through `main`.
- `Assets` is read-only and cannot touch the host filesystem.
- Bytecode images are integrity-checked with a checksum, not authenticated.
  Treat an image like a binary: run images you built or trust.
- The VM's step and depth limits reduce accidental damage, not a determined
  attacker. A process sandbox is still the host's job; the design chapter 13
  describes the intended capability policy.
- A native executable has the operating system's full authority, exactly like a
  C program. Capabilities are enforced by the compiler and standard library, not
  by a kernel boundary.

## 25.10 Command reference

```bash
# 1. Interpret
morrow run app.morrow one two

# 2. Native
morrow build app.morrow -O2 -o app
morrow build app.morrow --target aarch64-linux-gnu -Os -o app-arm
morrow target list

# 3. Bytecode + VM
morrow build --bytecode app.morrow -o app.mbc
morrow vm app.mbc one two

# 4. Fused (legacy compiler host)
morrow build --fused app.morrow --assets assets -o app
./app one two

# 5. Multi-target fused with prebuilt MorrowVM runtimes
morrow build --fused --target linux-x86_64 app.morrow
morrow build --fused --target linux-x86_64 --target windows-x86_64 app.morrow -o dist
morrow build --fused --target all app.morrow
morrow target list

# 6. True VM-fused (prebuilt runtime + embedded MPK, no native compiler)
morrow build --fused-vm app.morrow
morrow build --fused-vm --release --assets assets --target linux-x86_64 app.morrow
morrow build --fused-vm --target all app.morrow -o dist
morrow build --fused-vm --offline --runtime-tag v0.6.2 --target linux-x86_64 app.morrow
```

Exit codes: `0` success, `1` compile/runtime failure, `2` usage error, `101` an
uncaught panic (including a failed assertion or checked-arithmetic overflow),
matching the interpreter.

## 25.11 Roadmap

1. Fixed-width bytecode lowering with a verifier, keeping the container.
2. Cranelift native backend for the full scalar core, then aggregates.
3. Expand the direct native tier to records, enums, lists and errors, driven by
   conformance tests, never by shortcuts.
4. Debug information mapping generated C and bytecode back to Morrow spans.
5. Cross-toolchain CI for at least one non-host target per OS family.
6. Signed fused images and an optional compressed payload.
