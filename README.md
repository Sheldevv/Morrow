# Morrow

**Write naturally. Understand completely. Build anything.**

Morrow is a general-purpose programming language designed so that a beginner, an
application developer, and a systems programmer can use *one* language, *one*
mental model, and *one* toolchain — without a cliff between "the easy part" and
"the real part".

This repository holds the design specification **and a working reference
toolchain**. The toolchain is v0.5: a real lexer, parser, type checker,
interpreter, portable bytecode VM, native compiler, fused distribution model,
package tooling, a self-hosted package registry, toolchains and a website. It is not the finished language;
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) states exactly what works
and what does not. Every claim about performance in the specification is a
*design argument*, not a measurement, and is labelled as such.

## Guides

Task guides are in [docs/](docs/README.md): getting started, installation, the
command reference, packages, the registry API, toolchains, plugins, the
website, CI/CD, editor support and troubleshooting. Every example is indexed in
[examples/README.md](examples/README.md).

Editors: `morrow lsp` is a language server with diagnostics, completion, hover,
signature help, go-to-definition, inlay hints and semantic tokens. It reads
`morrow.toml` and `[language] oop_mode`, loads project source files, logical
packages and dependencies through the shared checker, and reloads when the
manifest or a project `.morrow` source changes. Ready-made extensions live in
[`editors/vscode`](editors/vscode/README.md) and
[`editors/zed`](editors/zed/README.md); [docs/editors.md](docs/editors.md) has
the setup steps and the limits.

## Run it now

```bash
cargo build
./target/debug/morrow run examples/hello.morrow
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow run examples/args.morrow one two
./target/debug/morrow test examples/tests.morrow
python3 tools/check_examples.py --historical

./target/debug/morrow new hello
cd hello
../target/debug/morrow run
```

Requirements: Rust 1.100.1 (pinned in `rust-toolchain.toml`) and, for native builds, a C11
compiler (`cc`, `gcc` or `clang`). The front end and runtime use only `serde`
and `bincode`. The CLI, package and registry crates also use `serde_json`,
`toml`, `sha2`, `flate2`, `ureq` and `ed25519-dalek`.

```morrow
fn main() {
    print("Hello from Morrow!")
}
```

Implemented: lexer, parser, type checker, typed failure propagation, explicit
`Result`, copy semantics, capabilities, methods, closures, patterns, `defer`,
`List`/`Map`, immutable and `for mut` iteration, a first-class `Json` type, `Fs`
file access, embedded assets, a test runner and a CLI. Also implemented: four
execution models that share the front end and semantic reference.

The language now includes the `Number` type (keeps an underlying `Int` or
`Float`, interoperates with `Int`/`Float`/`Double` in strict mode), transparent
type aliases (`alias` and `type`, built-in `String`/`Integer`/`Boolean`/`Double`,
cycle and `Decimal` diagnostics), unified `class` / `data class` / `type`
declaration styles with automatic and custom constructors, `init` and implicit
read-only `self` methods, and `@struct` / `@cstruct` / `extern c type`
attributes on the same product model. Concise collection and map types use
known type names, never capitalization, to separate maps from records. See
[docs/types-and-classes.md](docs/types-and-classes.md). `Number` and project
classes work in the interpreter, bytecode VM, fused executables and WebAssembly;
the native direct backend refuses them with `N001`.

The v0.5 ecosystem adds a self-hosted registry with accounts, tokens,
organizations, ownership, yanking and reports; remote and git dependencies with
a lockfile, shared cache and offline installs; semantic versioning; Ed25519
package signatures; declarative toolchains with permission grants; a static
website with searchable docs, package pages, an account dashboard and downloads
read from GitHub Releases; and CI/CD workflows that build release archives,
checksums and metadata. Run `morrow registry serve --website website` for a
local self-hosted registry and site. A hosted copy runs on FreeBuff Sites at
<https://morrow-mp0kh0.freebuff.site>, including a browser playground
([`#/playground`](https://morrow-mp0kh0.freebuff.site/#/playground)) that runs
the bytecode VM, the interpreter and the native C generator through WebAssembly
in a Web Worker, and embeds Monaco Editor with Morrow syntax highlighting, so
users can edit and run the examples without installing anything. A Playwright
browser test suite runs in CI; see [docs/ci-cd.md](docs/ci-cd.md).

`morrow check`, `morrow run`, `morrow test` and `morrow lsp` import direct
project dependencies and project source files, including Morrow source
libraries, `.mh` headers, declarations extracted from C headers, logical
packages, selected declarations, namespace aliases, brace groups and `*`
globs. Three project modes are selected with `[language] oop_mode = "project" |
"file" | "hybrid"` (default `hybrid`). See [docs/modules.md](docs/modules.md)
and [docs/libraries.md](docs/libraries.md). Native, bytecode and fused
`morrow build` include multi-file project sources; native builds link C
libraries, `--fused` C-library builds use the native standalone executable,
`--fused-vm` builds embed target shared libraries and call them through the
runtime FFI, and bytecode builds reject C-library imports. Calling a C function
in the interpreter outside a VM-fused payload panics with an explicit message.

Implemented for this milestone: user generic functions and generic methods
with inference and explicit type arguments, `Queue`, `Stack`, `Deque` and
`TextBuilder`, Unicode-aware text indexing, hex/Base64/UTF-8/code-point helpers,
eager collection conversions, and richer `Option`/`Result`/`Range` helpers.

Not implemented yet: copy-on-write storage, regions, traits and trait bounds,
user generic types and aliases, const generics, lazy iterators and collection
interfaces, concurrency, GC, general FFI, a fixed-width bytecode lowering and
native code for aggregates. Multi-file source modules and pure-Morrow
dependency modules build in native, bytecode and fused modes; packaged C
libraries build natively and can be packaged into `--fused-vm` executables when
each target has a shared library under `native/<platform>/`. The native
backend covers the scalar core and refuses the rest with `N001`; the fused
model runs the full language.
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) is the exact matrix.

See [ARCHITECTURE.md](ARCHITECTURE.md), [spec/25](spec/25-execution-models.md),
[spec/26](spec/26-ecosystem.md) and [DECISIONS.md](DECISIONS.md).

## Five ways to run one program

```bash
# 1. Interpret the source.
morrow run app.morrow one two

# 2. Compile to a native executable (C11 backend, -O0 .. -Oz, --target).
morrow build app.morrow -O2 -o app
./app one two

# 3. Compile to a portable bytecode image and run it in the Morrow VM.
morrow build --bytecode app.morrow -o app.mbc
morrow vm app.mbc one two             # a package also works: morrow vm app.mpk

# 4. Fuse the VM and the image into one self-contained executable.
morrow build --fused app.morrow --assets assets -o app
./app one two

# 5. Build pure-Morrow fused executables for one or more targets with prebuilt
#    MorrowVM runtimes. No C compiler and no Morrow install on the target are needed.
morrow build --fused --target linux-x86_64 app.morrow -o app-linux
morrow build --fused --target linux-x86_64 --target windows-x86_64 app.morrow -o dist
morrow build --fused --target all app.morrow -o dist

# 6. Distinct VM-fused model: prebuilt MorrowVM runtime + embedded MPK payload.
#    No local C compiler, cross-compiler or SDK is used; C libraries use
#    packaged target shared libraries and the runtime FFI.
morrow build --fused-vm --target linux-x86_64 app.morrow -o app-linux
morrow build --fused-vm --target all app.morrow -o dist
```

The interpreter is the semantic reference. `examples/models.morrow` runs through
the shared models and is checked for identical output in the test suite. The
native tier covers a documented core and refuses unsupported constructs with a
clear error; the fused tiers run the whole language.

The bytecode container is versioned (`MBC1`), checksummed and validated before
execution. A fused executable is the VM host plus that same image and its
assets, detected through a footer. Without an explicit target, `--fused` copies
the running compiler host and strips its debug information before appending the
payload. With `--target NAME` (or `--target all`), the compiler compiles the MPK
image once, obtains the matching official `morrowvm-*` runtime for each of the
five supported targets from GitHub release metadata, verifies its SHA-256,
caches it, and appends the same image. Multi-target output is written to
`dist/<target>/<app>[.exe]` (or `<output-root>/<target>/...` with `-o DIR`), and
a failure for one target does not stop the others. Foreign runtimes are never
executed or stripped during packaging.

`--fused-vm` is the distinct compiler-independent VM-fusion mode. It always
uses a prebuilt target runtime (requiring the v0.6.2 `MORROW-VMFUSE-1` marker)
plus the embedded MPK payload, reports both explicitly, and never invokes any C
compiler, cross-compiler or SDK. For a C-library application, each dependency's
matching `native/<platform>/` shared library and a version 2 C ABI manifest
(with the target and resolved struct layouts) are embedded as reserved MPK
assets; the runtime extracts them to a private temporary directory, loads them
with the platform dynamic loader and calls the declared C functions through its
FFI layer. Static-only or missing target libraries fail before packaging with
guidance; there is no silent fallback to native compilation. C ABI support
covers scalar integers, floats, booleans, chars, strings, text lists, integer
arrays and pointers, opaque handles, C structs passed and returned by value
(nested structs, fixed/char arrays, typedef aliases), struct pointers, and
struct field access, with target-dependent layouts and x86_64 System V, Windows
x64 and AArch64 calling conventions. Unions, bitfields, complex numbers,
callbacks/function pointers, variadics, mutable array write-back and ownership
transfer report unsupported errors. The v0.6.2 Windows x64 stub uses the
Windows positional argument registers/stack and `sret` in `rcx`; the old stub
used SysV registers and crashed on the first FFI call. The
[raylib FlappyBird example](examples/raylib-flappybird) verifies real raylib
struct marshalling and assets on Linux x86_64 and Windows x86_64 via Wine (macOS
and AArch64 were assembled, not executed here). Do not run `strip` or `upx` on
a finished fused program: they rewrite the file from its sections, delete the
payload, and the program then reports the missing payload and exits 1. See
[spec/25-execution-models.md](spec/25-execution-models.md) for the format,
compatibility rules, target table and limits, and [docs/cli.md](docs/cli.md)
for runtime cache, offline and checksum behavior.

## Packages, libraries, toolchains and plugins

Morrow has a second portable format: `.mpk`, a versioned package with a
manifest, indexed entries, SHA-256 hashes, per-entry compression and optional
dependencies. It is a purpose-built container, not a renamed ZIP. Four package
kinds share it: applications, Morrow libraries, Morrow C libraries and
toolchains. The first official libraries are in [`libraries/`](libraries/README.md):
`@morrow/gfx`, `@morrow/gui` and `@morrow/raylib`, with `.mpk` files ready for
upload in `dist/packages/`.

```bash
morrow registry serve --website website   # API, packages and website on one address
morrow pkg register --username alice --password '...' --registry http://127.0.0.1:8787
morrow package .                       # build name-version.mpk
morrow inspect app-0.1.0.mpk --list --verify
morrow pkg add geometry                # from the registry (or --path DIR / --git URL)
morrow pkg install                     # resolve, verify, cache; write morrow.lock
morrow pkg tree --json
morrow pkg keygen -o alice.key
morrow pkg publish . --sign alice.key  # immutable version with signature
morrow pkg search geometry --json
morrow pkg verify geometry-1.0.0.mpk --public-key HEX
morrow toolchain install custom-toolchain
morrow toolchain use custom@0.1.0
morrow build --toolchain custom src/main.morrow -o app
morrow plugin install ../morrow-wasm    # copy only; never executes on install
```

See [docs/packages.md](docs/packages.md) for the package format, dependency
rules, signatures and the registry workflow, [docs/registry.md](docs/registry.md)
for the registry API, self-hosting and the hosted deployment, and
[docs/toolchains.md](docs/toolchains.md) for declarative toolchains.

An `.mpk` can carry bytecode, resources, docs, generated headers, native
libraries and nested or extracted dependencies. Morrow libraries are checked
without a `main` and packaged with a JSON `.mh` header generated from public
declarations (including public extension methods) and JSDoc/`@doc` metadata.
Headers can be rendered without source:

```bash
morrow doc --json examples/ecosystem/src/main.morrow > api.mh
morrow doc --from-header api.mh
```

### Importing a library

Add the dependency to `morrow.toml`, then import it:

```morrow
use geometry          // exposes Rect, wider(...), countValid(...) directly
use raylib as rl      // exposes rl.InitWindow(...), rl.Vector2, rl.LIGHTGRAY

fn main() {
    let r: Rect = { width: 4, height: 5 }
    print(r.area())
}
```

`use NAME` exposes the library's public functions, types, enums, constants,
variant paths and public `extend` methods without a prefix. `use NAME as alias`
exposes them only through `alias.Name`. `import` is a synonym for `use`, and
project files support logical `package` declarations, package globs, explicit
file imports and brace groups under the selected OOP mode (see
[docs/modules.md](docs/modules.md)). Public `extend` methods work on values of
imported types. Path dependencies, project and shared cache packages, and
registry packages downloaded on demand are supported; git dependencies must be
installed into the cache first. C headers contribute types, constants and
function signatures with parameters and comments for checking, completion and
hover; C function bodies are not translated.

The interpreter, checker, test runner and language server load modules. Native,
bytecode and fused `morrow build` include multi-file project sources. Native
builds link C libraries, `--fused` C-library builds use the native standalone
executable, `--fused-vm` builds embed packaged target shared libraries and use
the runtime FFI (including structs by value/pointers and target ABI layouts),
and bytecode builds reject C-library imports.

Plugins are separate executables with `plugin.toml`, an API version and declared
permissions. The CLI checks both before starting one, and installation never
runs plugin code. This is explicit policy, not an OS sandbox. See
[docs/plugins.md](docs/plugins.md) and [spec/26](spec/26-ecosystem.md).

The website in [`website/`](docs/website.md) is served by the registry and is
also hosted at <https://morrow-mp0kh0.freebuff.site>. It includes documentation
search with Stable and Development channels, generated API reference, package
and toolchain pages, accounts and a dashboard, and a downloads page that reads
GitHub Releases directly. CI and release automation are in
`.github/workflows/`; the first published release was
[v0.5.0](https://github.com/Sheldevv/Morrow/releases/tag/v0.5.0), and the latest
is [v0.6.4](https://github.com/Sheldevv/Morrow/releases/tag/v0.6.4). Releases
include CLI and VM archives for five targets (also used as prebuilt runtimes by
multi-target fused builds), the VS Code `.vsix` and the Zed extension package.
See [docs/ci-cd.md](docs/ci-cd.md).

## Syntax and data design

[SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md) records the design. The redesigned
syntax is implemented: `[1, 2, 3]` for lists, `{ name: "Ada", age: 36 }` for
records, `map { "ada": 36 }` for maps, a first-class `Json` type, `view T` for
read views, `T?` for `Option<T>`, `0..n`/`0..=n` ranges and the `|>` pipeline.
Type syntax also accepts `T[]` for `List<T>`, `T[N]` for a fixed array and
`{K: V}` for `Map<K, V>`. A braced record type is written as `type Name = { ... }`;
in a signature, braces are always a map type (see `DECISIONS.md` D26 for the
one-field spelling rule).

[examples/](examples) uses the redesigned syntax and runs; its
exact output is checked through [examples/manifest.tsv](examples/manifest.tsv).
[examples/v0.1/](examples/v0.1) keeps the old programs as history. There is no
separate proposal directory: supported sketches were promoted, and the rest are
design text in [SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md). See
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) for the exact matrix and
[MIGRATION.md](MIGRATION.md) for the breaking changes.

---

## The one idea

Most languages force a choice between three bad options:

| Option | Example | What you get | What you pay |
|---|---|---|---|
| Uniform convenience | Python, Go, Java | Easy start, one mental model | A runtime you cannot remove; systems work needs another language |
| Uniform explicitness | Rust, C++ | Full control | You must learn ownership, lifetimes and concurrency *before* your second program |
| Two languages in a trench coat | C++ + Rust-isms, Swift + `unsafe`, C# + `Span` | Both, in theory | A cliff at the boundary, and two sets of rules to keep in your head |

Morrow's answer is not "add more features". It is a single mechanism:
**every guarantee has three levels of proof, and the language is the same at all
three levels.**

1. **Inferred.** The compiler proves the property or supplies a documented
   runtime fallback. The programmer writes nothing.
2. **Checked.** The programmer writes a small local annotation. The compiler
   verifies it and rejects the program if it does not hold.
3. **Ruled.** A *profile* (a build-wide choice of runtime and target) forbids
   whole classes of behaviour: no allocation, no blocking, no unwinding, no
   garbage collector, no operating system.

The same source text is valid at level 1 and level 3. What changes is how much
the compiler must prove, and what the runtime is allowed to do. A beginner's
program and a kernel component are written in the same language, with the same
keywords, the same types, and the same standard library shape.

Four subsystems carry that idea:

- **Regions** are the single memory abstraction. Stack frames, arenas,
  reference-counted heaps, garbage-collected heaps and foreign memory are all
  regions with different *policies*. Ownership and borrowing are not a separate
  feature; they are the static part of region discipline.
- **Views** (`view T` read, `mut T` write; `&T` is a legacy spelling) are the only way to share access. All
  mutation requires either a unique view or an explicit synchronisation type.
  Data-race freedom falls out of the same rule.
- **Capabilities** are values you must hold to do anything outside the program:
  read a file, open a socket, read the clock, load a plugin. Authority is a
  parameter, not an ambient right.
- **Effects** describe cost and control flow, not permission: `alloc`,
  `suspend`, `block`, `panic`, `unsafe`. They are inferred, shown by the
  tooling, and can be forbidden by a profile.

That is the whole design. The rest of the specification works out the
consequences.

---

## A first look

```morrow
use std.net.{Net, http}

fn main(net: Net) throws HttpError {
    let page = http.get("https://example.com", net)?
    print("Got {page.body.len()} bytes")
}
```

The `net: Net` parameter is how this program earns the right to open a socket.
The `throws HttpError` is part of the function's type. The `?` propagates the
error. Nothing here needs a lifetime annotation, a runtime class, a decorator,
or an `async` keyword. This snippet is a design sketch: `std.net` is not part of
the reference toolchain yet. The runnable programs are in [examples/](examples).

The same language, pressed down to the metal:

```morrow
@layout(c)
type Header = {
    magic: u32
    version: u16
    flags: u16
}

fn parseHeader(raw: view [u8]) -> Header? {
    if raw.len() < 8 { return .None }
    return .Some(Header {
        magic:   u32.fromLeBytes(raw.view(0..4)),
        version: u16.fromLeBytes(raw.view(4..6)),
        flags:   u16.fromLeBytes(raw.view(6..8)),
    })
}
```

No allocation, no bounds check that survives optimisation, no runtime, no
garbage collector, no hidden exception table. Same language. The layout and
byte-conversion APIs in this snippet are likewise design-only; see
[IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md).

---

## Contents

| # | Chapter | What it settles |
|---|---|---|
| 00 | [Vision and principles](spec/00-vision.md) | The problem, the thesis, the cost model, the vocabulary |
| 01 | [Syntax](spec/01-syntax.md) | Lexical rules, declarations, expressions, patterns, optional indentation |
| — | [Grammar (EBNF)](spec/grammar.ebnf) | The normative surface grammar |
| 02 | [Type system](spec/02-types.md) | Inference, generics, sums, traits, variance, refinements, `Any` |
| 03 | [Memory and regions](spec/03-memory.md) | Ownership, views, regions, COW, drop, GC, `unsafe`, exact guarantees |
| 04 | [Errors and contracts](spec/04-errors.md) | Typed failure propagation, `Result`, `?`, `catch`, panic, pre/postconditions |
| 05 | [Objects and data](spec/05-objects.md) | `type`, `enum`, `trait`, `extend`, delegation, dynamic dispatch |
| 06 | [Concurrency](spec/06-concurrency.md) | Tasks, scopes, cancellation, data-race freedom, determinism, GPU |
| 07 | [Effects and capabilities](spec/07-effects.md) | The effect set, capability passing, `with`, purity, profiles |
| 08 | [Compile-time programming](spec/08-comptime.md) | `comptime`, const generics, typed derives, limits |
| 09 | [Compiler architecture](spec/09-compiler.md) | Pipeline, IRs, queries, borrow checking, backends, diagnostics |
| 10 | [Runtime architecture](spec/10-runtime.md) | Profiles, modular runtime, GC design, scheduler, startup |
| 11 | [Interoperability](spec/11-ffi.md) | C, C++, Rust, embedding, Wasm, runtime plugin ABI, CLI plugins |
| 12 | [Modules and packages](spec/12-modules.md) | Visibility, lockfiles, registry, reproducible builds |
| 13 | [Security model](spec/13-security.md) | Threat model, capability policy, sandboxing, supply chain |
| 14 | [Standard library](spec/14-stdlib.md) | The four tiers and what belongs in each |
| 15 | [Tooling](spec/15-tooling.md) | CLI, LSP, debugger, and what a good error looks like |
| 16 | [Performance strategy](spec/16-performance.md) | Cost model, optimisation plan, honest comparisons |
| 17 | [Code examples](spec/17-examples.md) | Runnable examples and design sketches |
| 18 | [Progressive control](spec/18-progressive.md) | One word-frequency task at three levels |
| 19 | [Learning Morrow](spec/19-learning.md) | Curriculum, terminology, teaching order |
| 20 | [Evolution and compatibility](spec/20-evolution.md) | Editions, semver, governance, ABIs |
| 21 | [Trade-off analysis](spec/21-tradeoffs.md) | 26 hard decisions, plus the full feature triage |
| 22 | [Known limitations](spec/22-limitations.md) | What Morrow is bad at, and what is unresolved |
| 23 | [Roadmap](spec/23-roadmap.md) | Phases, staffing, risk register |
| 24 | [Evaluation](spec/24-evaluation.md) | Honest scores against the thirteen criteria |
| 25 | [Execution models](spec/25-execution-models.md) | Interpreter, native, bytecode VM, fused images, conformance |
| 26 | [Ecosystem](spec/26-ecosystem.md) | Packages, headers, dependencies, plugins, trust |
| 27 | [Configurable leniency](spec/27-leniency.md) | Profiles, scopes, conversions, dynamic JSON values, isolation, guarantees |

---

## Status and conventions

- **Normative** statements use MUST / MUST NOT / SHOULD in the RFC sense.
  Chapters 01–07 and the grammar are normative for the current 0.5 line.
- **Design sketch** marks APIs and mechanisms that are specified in shape but
  not in full detail (most of the standard library and all of the graphics,
  GUI and GPU surface).
- **Unresolved** marks decisions deliberately left open, with the options and
  the current lean. There are 14 of them; see
  [limitations](spec/22-limitations.md#226-unresolved-decisions).
- Version `0.1` means "internally consistent and implementable as a prototype",
  not "stable". Nothing here is frozen.

## Three ways to read this

- **If you are learning languages:** read [00](spec/00-vision.md), then
  [17](spec/17-examples.md), then [19](spec/19-learning.md). You can skip the
  formal chapters.
- **If you want to build a compiler:** read [01](spec/01-syntax.md),
  [02](spec/02-types.md), [03](spec/03-memory.md), [09](spec/09-compiler.md) in
  that order, with the grammar open beside them.
- **If you are sceptical:** read [21](spec/21-tradeoffs.md),
  [22](spec/22-limitations.md), and [24](spec/24-evaluation.md). They are
  written to be argued with, and they name the places where Morrow loses.

## What makes this design different

Six decisions do most of the work. Each links to the chapter that defends it.

1. **`mut T` is a write view, not a mutable variable.** Rust spells both ideas
   with `mut`; Morrow uses `var` for rebinding and `mut T` for exclusive access.
   The two never collide. → [03](spec/03-memory.md#33-views)
2. **`throws E` is typed failure propagation; `Result<T, E>` is explicit data.**
   A throwing call has its ordinary value on success and a checked failure
   signal on error. `?` and `catch` handle both forms. Beginners get
   exceptions; experts can store a failure and pass it to generic code.
   → [04](spec/04-errors.md)
3. **Authority is a capability, cost is an effect.** Permission and performance
   are separate concerns with separate mechanisms, so neither needs annotation
   in ordinary code. → [07](spec/07-effects.md#71-two-axes-not-one)
4. **Arenas are regions, and regions are checked.** Arena allocation is not an
   `unsafe` performance trick; it is a checked, inferable lifetime discipline.
   → [03](spec/03-memory.md#31-the-single-abstraction-regions)
5. **GC-managed values cannot have destructors.** The type checker enforces it,
   so finalisers, resurrection, and non-deterministic resource release cannot
   exist. → [03](spec/03-memory.md#the-gc-rule)
6. **There is no `async`/`await`.** Suspension is an effect; the scheduler
   profile decides whether it is implicit or explicit. Function colouring
   disappears. → [06](spec/06-concurrency.md#61-the-two-decisions-that-shape-everything)
