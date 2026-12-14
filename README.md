# Morrow

**Write naturally. Understand completely. Build anything.**

Morrow is a general-purpose programming language designed so that a beginner, an
application developer, and a systems programmer can use *one* language, *one*
mental model, and *one* toolchain — without a cliff between "the easy part" and
"the real part".

This repository holds the design specification **and a working reference
toolchain**. The toolchain is v0.2: a real lexer, parser, type checker and
interpreter that runs the current example programs. It is not the finished
language; [IMPLEMENTATION_STATUS.md](IMPLEMENTATION_STATUS.md) states exactly
what works and what does not. Every claim about performance in the specification
is a *design argument*, not a measurement, and is labelled as such.

## Run it now

```bash
cargo build
./target/debug/morrow run examples/hello.morrow
./target/debug/morrow run examples/wordcount.morrow
./target/debug/morrow test examples/tests.morrow
python3 tools/check_examples.py --historical

./target/debug/morrow new hello
cd hello
../target/debug/morrow run
```

Requirements: stable Rust (tested with 1.100.1). The workspace has no external
dependencies.

```morrow
fn main() {
    print("Hello from Morrow!")
}
```

Implemented: lexer, parser, type checker, typed failure propagation, explicit
`Result`, copy semantics, capabilities, methods, closures, patterns, `defer`,
`List`/`Map`, immutable and `for mut` iteration, a first-class `Json` type, `Fs`
file access, a test runner and a CLI. Not implemented yet: native code
generation, copy-on-write storage, regions, traits, user generics, modules,
concurrency, GC, FFI and lazy iterators. The interpreter is the semantic
reference; there is no hidden native backend.

See [ARCHITECTURE.md](ARCHITECTURE.md) and [DECISIONS.md](DECISIONS.md).

## Syntax and data design

[SYNTAX-REDESIGN.md](SYNTAX-REDESIGN.md) records the design. The redesigned
syntax is implemented: `[1, 2, 3]` for lists, `{ name: "Ada", age: 36 }` for
records, `map { "ada": 36 }` for maps, a first-class `Json` type, `view T` for
read views, `T?` for `Option<T>`, `0..n`/`0..=n` ranges and the `|>` pipeline.
Type syntax also accepts `T[]` for `List<T>`, `T[N]` for a fixed array and
`{K: V}` for `Map<K, V>`.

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
byte-conversion APIs in this snippet are likewise design-only in v0.2; see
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
| 11 | [Interoperability](spec/11-ffi.md) | C, C++, Rust, embedding, Wasm, the plugin ABI |
| 12 | [Modules and packages](spec/12-modules.md) | Visibility, lockfiles, registry, reproducible builds |
| 13 | [Security model](spec/13-security.md) | Threat model, capability policy, sandboxing, supply chain |
| 14 | [Standard library](spec/14-stdlib.md) | The four tiers and what belongs in each |
| 15 | [Tooling](spec/15-tooling.md) | CLI, LSP, debugger, and what a good error looks like |
| 16 | [Performance strategy](spec/16-performance.md) | Cost model, optimisation plan, honest comparisons |
| 17 | [Code examples](spec/17-examples.md) | Twenty-three programs (three are package-API sketches) |
| 18 | [Progressive control](spec/18-progressive.md) | One word-frequency task at three levels |
| 19 | [Learning Morrow](spec/19-learning.md) | Curriculum, terminology, teaching order |
| 20 | [Evolution and compatibility](spec/20-evolution.md) | Editions, semver, governance, ABIs |
| 21 | [Trade-off analysis](spec/21-tradeoffs.md) | 26 hard decisions, plus the full feature triage |
| 22 | [Known limitations](spec/22-limitations.md) | What Morrow is bad at, and what is unresolved |
| 23 | [Roadmap](spec/23-roadmap.md) | Phases, staffing, risk register |
| 24 | [Evaluation](spec/24-evaluation.md) | Honest scores against the thirteen criteria |

---

## Status and conventions

- **Normative** statements use MUST / MUST NOT / SHOULD in the RFC sense.
  Chapters 01–07 and the grammar are normative for v0.2.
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
